/**
 * Persistent WebSocket transport for OpenAI Responses API (`wss://.../v1/responses`).
 *
 * Sign in with ChatGPT (`chatgpt.tokens.use.direct`) requires `store: false` and
 * forbids `previous_response_id` over HTTP, which prevents reliable prompt cache
 * reuse on stateless HTTP requests. Keeping one WebSocket per session lets
 * OpenAI retain connection-local state for `previous_response_id` continuation
 * (sending only newly appended user/tool items) and keeps the session pinned to
 * the same cache replica.
 *
 * Any upgrade failure disables WebSocket for that session and falls back
 * transparently to HTTP SSE; disconnects, 60-minute connection limits, token
 * rotations, compactions, and `previous_response_not_found` recover cleanly.
 *
 * One stream owns the session exclusively while it runs: a second concurrent
 * stream queues behind it instead of opening or stealing a socket. A stream
 * that ends without consuming a terminal response frame (the consumer
 * abandoned it, the connection dropped, or it is being retried) closes and
 * resets its own socket in its `finally` — conditional on still owning it —
 * so a late frame from an abandoned request can never be delivered as the
 * next turn's output, and the continuation chain restarts from a full input
 * on a fresh socket.
 */
import { responsesUrl } from "../profiles.js";
import { buildResponsesInput, type ResponsesItem } from "../normalize-responses.js";
import type { FinishReason, ModelEvent, ModelUsage, TranscriptMessage } from "../types.js";
import { VIDEO_METADATA_TOOL, VIDEO_READ_TOOL } from "../video.js";
import { TIMING_ITEM_TYPES } from "../persistent.js";
import {
  asNumber,
  asRecord,
  ChatHttpError,
  OVERFLOW,
  SUBSCRIPTION_SHARING_LIMIT_CODE,
  type ChatRequest,
} from "./chat.js";

const WS_OPEN = 1;
const WS_CONNECT_TIMEOUT_MS = 10_000;
/** Proactively roll over before OpenAI's 60-minute WebSocket connection cap. */
const WS_MAX_CONNECTION_AGE_MS = 55 * 60_000;

const SUBSCRIPTION_SHARING_LIMIT_MESSAGE =
  "Your ChatGPT per-app weekly usage limit for Moxen was reached. Raise or manage it in ChatGPT → Settings → Usage → App limits.";

export interface ResponsesSocket {
  readonly readyState: number;
  send(data: string): void;
  close(code?: number, reason?: string): void;
  addEventListener(type: "open", listener: () => void): void;
  addEventListener(type: "message", listener: (event: { readonly data: unknown }) => void): void;
  addEventListener(type: "error", listener: (event: unknown) => void): void;
  addEventListener(type: "close", listener: (event: { readonly code?: number; readonly reason?: string }) => void): void;
  removeEventListener(type: "open", listener: () => void): void;
  removeEventListener(type: "message", listener: (event: { readonly data: unknown }) => void): void;
  removeEventListener(type: "error", listener: (event: unknown) => void): void;
  removeEventListener(type: "close", listener: (event: { readonly code?: number; readonly reason?: string }) => void): void;
}

export type ResponsesWebSocketFactory = (
  url: string,
  headers: Record<string, string>,
) => ResponsesSocket;

export class ResponsesWsUpgradeError extends Error {
  constructor(message: string) {
    super(message);
    this.name = "ResponsesWsUpgradeError";
  }
}

export function responsesWsUrl(baseUrl: string): string {
  const httpUrl = responsesUrl(baseUrl);
  if (httpUrl.startsWith("https://")) return `wss://${httpUrl.slice("https://".length)}`;
  if (httpUrl.startsWith("http://")) return `ws://${httpUrl.slice("http://".length)}`;
  return httpUrl;
}

function defaultWebSocketFactory(url: string, headers: Record<string, string>): ResponsesSocket {
  const Ctor = globalThis.WebSocket as unknown as
    | (new (url: string, init?: { readonly headers?: Record<string, string> }) => ResponsesSocket)
    | undefined;
  if (typeof Ctor !== "function") {
    throw new ResponsesWsUpgradeError("WebSocket is not available in this runtime.");
  }
  return new Ctor(url, { headers });
}

function abortError(): Error {
  const error = new Error("The operation was aborted.");
  error.name = "AbortError";
  return error;
}

function usageFrom(response: Record<string, unknown>): ModelUsage | null {
  const usage = asRecord(response.usage);
  if (!usage) return null;
  const inputDetails = asRecord(usage.input_tokens_details);
  const cacheWrite = asNumber(inputDetails?.cache_write_tokens);
  return {
    inputTokens: asNumber(usage.input_tokens),
    outputTokens: asNumber(usage.output_tokens),
    cachedInputTokens: asNumber(inputDetails?.cached_tokens),
    ...(cacheWrite > 0 ? { cacheWriteTokens: cacheWrite } : {}),
    reasoningTokens: asNumber(asRecord(usage.output_tokens_details)?.reasoning_tokens),
  };
}

export function responsesEventError(event: Record<string, unknown>): {
  readonly status: number | null;
  readonly code: string | null;
  readonly message: string;
} {
  const nested =
    asRecord(asRecord(event.response)?.error) ??
    asRecord(event.error) ??
    event;
  const status = typeof event.status === "number" && Number.isFinite(event.status) ? event.status : null;
  const rawCode = nested.code;
  const code = typeof rawCode === "string" && rawCode.trim() !== "" ? rawCode.trim() : null;
  const rawMessage = nested.message ?? event.message;
  const message =
    typeof rawMessage === "string" && rawMessage.trim() !== ""
      ? rawMessage.trim()
      : "The model endpoint reported an error.";
  return { status, code, message };
}

export function responsesErrorToChatError(info: {
  readonly status: number | null;
  readonly code: string | null;
  readonly message: string;
}): ChatHttpError {
  if (info.code === SUBSCRIPTION_SHARING_LIMIT_CODE) {
    return new ChatHttpError(
      SUBSCRIPTION_SHARING_LIMIT_MESSAGE,
      info.status ?? 429,
      false,
      false,
      null,
      SUBSCRIPTION_SHARING_LIMIT_CODE,
    );
  }
  const retryable = info.status === 429 || (info.status !== null && info.status >= 500);
  return new ChatHttpError(
    info.message,
    info.status,
    OVERFLOW.test(info.message),
    retryable,
    null,
    info.code,
  );
}

/**
 * Shared stateful event reducer for OpenAI Responses API events (both HTTP SSE
 * and WebSocket frames).
 */
export class ResponsesEventReducer {
  private readonly streamedArguments = new Map<string, string>();
  private readonly yieldedCalls = new Set<string>();
  private sawCall = false;
  private summaryParts = 0;
  usage: ModelUsage | null = null;
  finish: FinishReason | null = null;
  responseId: string | null = null;
  completed = false;

  push(event: Record<string, unknown>): ModelEvent[] {
    const out: ModelEvent[] = [];
    const type = event.type;
    if (type === "response.created") {
      const id = asRecord(event.response)?.id;
      if (typeof id === "string" && id !== "") this.responseId = id;
    } else if (type === "response.output_text.delta" && typeof event.delta === "string") {
      if (event.delta !== "") out.push({ type: "text.delta", text: event.delta });
    } else if (
      (type === "response.reasoning_summary_text.delta" || type === "response.reasoning_text.delta") &&
      typeof event.delta === "string"
    ) {
      if (event.delta !== "") out.push({ type: "reasoning.delta", text: event.delta });
    } else if (type === "response.reasoning_summary_part.added") {
      if (this.summaryParts > 0) out.push({ type: "reasoning.delta", text: "\n\n" });
      this.summaryParts += 1;
    } else if (
      type === "response.function_call_arguments.delta" &&
      typeof event.item_id === "string" &&
      typeof event.delta === "string"
    ) {
      this.streamedArguments.set(event.item_id, `${this.streamedArguments.get(event.item_id) ?? ""}${event.delta}`);
    } else if (type === "response.output_item.done") {
      const item = asRecord(event.item);
      if (item?.type === "function_call" && typeof item.name === "string") {
        const id =
          typeof item.call_id === "string" && item.call_id !== ""
            ? item.call_id
            : typeof item.id === "string"
              ? item.id
              : `call_${this.yieldedCalls.size}`;
        if (!this.yieldedCalls.has(id)) {
          this.yieldedCalls.add(id);
          this.sawCall = true;
          const args =
            typeof item.arguments === "string" && item.arguments.trim() !== ""
              ? item.arguments
              : (this.streamedArguments.get(typeof item.id === "string" ? item.id : "") ?? "");
          out.push({ type: "tool.call", call: { id, name: item.name, arguments: args.trim() === "" ? "{}" : args } });
        }
      } else if (
        (item?.type === "video_metadata_call" || item?.type === "video_read_call") &&
        item.execution === "client" &&
        typeof item.call_id === "string" &&
        item.call_id !== ""
      ) {
        // A video request Moxen answers: the item goes back verbatim before its
        // result, and the loop runs it like a tool call carrying the item.
        if (!this.yieldedCalls.has(item.call_id)) {
          this.yieldedCalls.add(item.call_id);
          this.sawCall = true;
          out.push({ type: "reasoning.item", item: { format: "responses", item: { ...item }, always: true } });
          out.push({
            type: "tool.call",
            call: { id: item.call_id, name: item.type === "video_metadata_call" ? VIDEO_METADATA_TOOL : VIDEO_READ_TOOL, arguments: JSON.stringify(item) },
          });
        }
      } else if (typeof item?.type === "string" && TIMING_ITEM_TYPES.has(item.type)) {
        // A persistent turn's deadline, time reminders and clock reads: kept in order, replayed verbatim.
        out.push({ type: "reasoning.item", item: { format: "responses", item: { ...item }, always: true } });
      } else if (
        item?.type === "reasoning" &&
        typeof item.encrypted_content === "string" &&
        item.encrypted_content !== ""
      ) {
        out.push({
          type: "reasoning.item",
          item: {
            format: "responses",
            item: {
              type: "reasoning",
              summary: Array.isArray(item.summary) ? item.summary : [],
              encrypted_content: item.encrypted_content,
            },
          },
        });
        this.summaryParts = 0;
      }
    } else if (type === "response.completed" || type === "response.incomplete") {
      const done = asRecord(event.response) ?? {};
      const id = done.id;
      if (typeof id === "string" && id !== "") this.responseId = id;
      this.usage = usageFrom(done) ?? this.usage;
      const reason = asRecord(done.incomplete_details)?.reason;
      this.finish =
        reason === "max_output_tokens"
          ? "length"
          : reason === "reasoning_deadline_exceeded"
            ? "deadline"
            : reason === "content_filter"
            ? "filter"
            : this.sawCall
              ? "tool-calls"
              : "stop";
      this.completed = type === "response.completed";
    } else if (type === "response.failed" || type === "error") {
      throw responsesErrorToChatError(responsesEventError(event));
    }
    return out;
  }
}

async function decodeSocketData(data: unknown): Promise<string | null> {
  if (typeof data === "string") return data;
  if (data instanceof ArrayBuffer) return Buffer.from(data).toString("utf8");
  if (ArrayBuffer.isView(data)) return Buffer.from(data.buffer, data.byteOffset, data.byteLength).toString("utf8");
  if (typeof Blob !== "undefined" && data instanceof Blob) return await data.text();
  return null;
}

export interface ResponsesWsSessionOptions {
  readonly webSocketFactory?: ResponsesWebSocketFactory | undefined;
  readonly connectTimeoutMs?: number | undefined;
  readonly maxConnectionAgeMs?: number | undefined;
  readonly now?: (() => number) | undefined;
}

/** Stream iterator as returned by `ResponsesWsSession.stream`: `return()` frees a waiting owner at once. */
export interface ResponsesWsStream extends AsyncIterableIterator<ModelEvent> {
  next(...args: [] | [undefined]): Promise<IteratorResult<ModelEvent, unknown>>;
  return?(value?: unknown): Promise<IteratorResult<ModelEvent, unknown>>;
  throw?(error?: unknown): Promise<IteratorResult<ModelEvent, unknown>>;
}

/**
 * Iterator wrapper around one owned or queued stream (LOCAL-009, LOCAL-013).
 * Uses the stream's single cancellation callback so `return()` immediately
 * unblocks owner waits, handshakes, and frame reads instead of queueing behind
 * an unresolved `next()`, and guards `next()` against delivering any buffered
 * frame after cancellation.
 */
class ResponsesWsStreamHandle implements ResponsesWsStream {
  constructor(
    private readonly inner: AsyncGenerator<ModelEvent>,
    private readonly cancelSignal: AbortSignal,
    private readonly cancel: () => void,
    private readonly cleanup: () => void,
  ) {}

  [Symbol.asyncIterator](): ResponsesWsStream {
    return this;
  }

  async next(...args: [] | [undefined]): Promise<IteratorResult<ModelEvent, unknown>> {
    if (this.cancelSignal.aborted) {
      this.cleanup();
      void this.inner.return(undefined).catch(() => undefined);
      throw abortError();
    }
    try {
      const result = await this.inner.next(...args);
      if (result.done) {
        this.cleanup();
        return result;
      }
      if (this.cancelSignal.aborted) {
        this.cleanup();
        void this.inner.return(undefined).catch(() => undefined);
        throw abortError();
      }
      return result;
    } catch (error) {
      this.cleanup();
      throw error;
    }
  }

  async throw(error?: unknown): Promise<IteratorResult<ModelEvent, unknown>> {
    try {
      return await this.inner.throw(error);
    } finally {
      this.cleanup();
    }
  }

  async return(value?: unknown): Promise<IteratorResult<ModelEvent, unknown>> {
    this.cancel();
    try {
      return await this.inner.return(value);
    } finally {
      this.cleanup();
    }
  }
}

/**
 * Per-session persistent WebSocket connection to OpenAI's Responses API.
 * Owns one open socket and tracks the last completed `response.id` + transcript
 * prefix so subsequent steps send only newly appended items.
 */
export class ResponsesWsSession {
  private readonly factory: ResponsesWebSocketFactory;
  readonly hasCustomFactory: boolean;
  private readonly connectTimeoutMs: number;
  private readonly maxConnectionAgeMs: number;
  private readonly now: () => number;

  private socket: ResponsesSocket | null = null;
  /** Exclusive owner token of the stream currently running, if any. */
  private streamOwner: object | null = null;
  private readonly streamWaiters: Array<{ wake: () => void }> = [];
  /** Socket currently mid-handshake; closed by close()/cancel so it can never send after shutdown. */
  private connectingSocket: ResponsesSocket | null = null;
  /** Session-wide close signal wired into every active/queued stream's cancellation controller (LOCAL-013). */
  private readonly closeController = new AbortController();
  private connectedUrl: string | null = null;
  private connectedApiKey: string | undefined = undefined;
  private connectedAt = 0;
  private lastResponseId: string | null = null;
  private sentPrefix: readonly TranscriptMessage[] | null = null;
  private lastConfigKey: string | null = null;
  private disabled = false;
  private closed = false;

  constructor(options: ResponsesWsSessionOptions = {}) {
    this.hasCustomFactory = options.webSocketFactory !== undefined;
    this.factory = options.webSocketFactory ?? defaultWebSocketFactory;
    this.connectTimeoutMs = options.connectTimeoutMs ?? WS_CONNECT_TIMEOUT_MS;
    this.maxConnectionAgeMs = options.maxConnectionAgeMs ?? WS_MAX_CONNECTION_AGE_MS;
    this.now = options.now ?? Date.now;
  }

  get isDisabled(): boolean {
    return this.disabled || this.closed;
  }

  /** Forget the continuation chain (e.g. after compaction or error) while keeping the socket open. */
  resetChain(): void {
    this.lastResponseId = null;
    this.sentPrefix = null;
    this.lastConfigKey = null;
  }

  /** Close the underlying WebSocket and clear all continuation state. */
  resetSocket(): void {
    this.resetChain();
    const current = this.socket;
    this.socket = null;
    this.connectedUrl = null;
    this.connectedApiKey = undefined;
    this.connectedAt = 0;
    if (current) {
      try {
        current.close(1000, "client reset");
      } catch {
        // Best-effort close.
      }
    }
  }

  /** Permanently close this session's WebSocket (called when the Harness session ends). */
  close(): void {
    this.closed = true;
    this.resetSocket();
    // A socket still mid-handshake must not be allowed to install itself or
    // send after shutdown: close it now; ensureOpen rechecks cancellation after
    // the handshake resolves and refuses to install it.
    const connecting = this.connectingSocket;
    this.connectingSocket = null;
    if (connecting) {
      try {
        connecting.close(1000, "session closed");
      } catch {
        // Best-effort.
      }
    }
    this.streamOwner = null;
    // Abort every active and queued stream (owner wait, handshake, frame read)
    // through the single per-stream cancellation mechanism (LOCAL-013).
    if (!this.closeController.signal.aborted) this.closeController.abort();
    for (const entry of this.streamWaiters.splice(0)) entry.wake();
  }

  /** True when the given stream owner still owns the session's current socket. */
  private ownsSocket(owner: object, socket: ResponsesSocket): boolean {
    return this.streamOwner === owner && this.socket === socket;
  }

  private async ensureOpen(
    url: string,
    apiKey: string | undefined,
    cancelSignal: AbortSignal,
    owner: object,
  ): Promise<{ readonly socket: ResponsesSocket; readonly reused: boolean }> {
    if (this.closed || cancelSignal.aborted) throw abortError();
    const age = this.now() - this.connectedAt;
    if (
      this.socket !== null &&
      this.socket.readyState === WS_OPEN &&
      this.connectedUrl === url &&
      this.connectedApiKey === apiKey &&
      age < this.maxConnectionAgeMs
    ) {
      return { socket: this.socket, reused: true };
    }
    this.resetSocket();
    const headers: Record<string, string> = {};
    if (apiKey) headers.authorization = `Bearer ${apiKey}`;
    let socket: ResponsesSocket;
    try {
      socket = this.factory(url, headers);
    } catch (cause) {
      // A custom factory that cancelled the stream (via return(), abort, or
      // close()) before throwing must not disable WebSockets for the session
      // (LOCAL-013).
      if (this.closed || cancelSignal.aborted) throw abortError();
      this.disabled = true;
      throw new ResponsesWsUpgradeError(cause instanceof Error ? cause.message : String(cause));
    }

    // The factory itself may have run synchronously — a custom factory that
    // called close(), abort(), or return() before returning a socket that never
    // opens: recheck and close the returned socket right away, without
    // installing a handshake (LOCAL-009, LOCAL-013).
    if (this.closed || cancelSignal.aborted || !this.ownsStream(owner)) {
      try {
        socket.close();
      } catch {
        // Best-effort.
      }
      throw abortError();
    }

    // Track the connecting socket so close() and cancellation can shut it down
    // even before the handshake continuation runs.
    this.connectingSocket = socket;
    try {
      await this.handshake(socket, cancelSignal);
    } finally {
      if (this.connectingSocket === socket) this.connectingSocket = null;
    }

    // Recheck shutdown, cancellation, and ownership between the `open` event
    // and this continuation so a dead or superseded stream never installs or
    // sends on the socket.
    if (this.closed || cancelSignal.aborted || !this.ownsStream(owner)) {
      try {
        socket.close();
      } catch {
        // Best-effort.
      }
      throw abortError();
    }

    this.socket = socket;
    this.connectedUrl = url;
    this.connectedApiKey = apiKey;
    this.connectedAt = this.now();
    return { socket, reused: false };
  }

  private handshake(socket: ResponsesSocket, cancelSignal: AbortSignal): Promise<void> {
    return new Promise<void>((resolve, reject) => {
      let settled = false;
      let timer: ReturnType<typeof setTimeout> | undefined;
      const cancelled = (): boolean => this.closed || cancelSignal.aborted;
      const cleanup = () => {
        if (timer !== undefined) clearTimeout(timer);
        socket.removeEventListener("open", onOpen);
        socket.removeEventListener("error", onError);
        socket.removeEventListener("close", onClose);
        cancelSignal.removeEventListener("abort", onCancel);
      };
      const fail = (err: Error) => {
        if (settled) return;
        settled = true;
        cleanup();
        try {
          socket.close();
        } catch {
          // Best-effort.
        }
        // Any cancellation during the handshake is cancellation, never a
        // transport upgrade failure.
        reject(cancelled() ? abortError() : err);
      };
      const onOpen = () => {
        if (settled) return;
        settled = true;
        cleanup();
        resolve();
      };
      const onError = () => {
        if (cancelled()) {
          fail(abortError());
          return;
        }
        this.disabled = true;
        fail(new ResponsesWsUpgradeError("Could not open Responses WebSocket connection."));
      };
      const onClose = (event: { readonly code?: number; readonly reason?: string }) => {
        if (cancelled()) {
          fail(abortError());
          return;
        }
        this.disabled = true;
        fail(new ResponsesWsUpgradeError(`Responses WebSocket closed during handshake (${event.code ?? 0}).`));
      };
      const onCancel = () => fail(abortError());
      if (cancelled()) {
        fail(abortError());
        return;
      }
      timer = setTimeout(() => {
        if (cancelled()) {
          fail(abortError());
          return;
        }
        this.disabled = true;
        fail(new ResponsesWsUpgradeError("Timed out opening Responses WebSocket connection."));
      }, this.connectTimeoutMs);
      timer.unref?.();
      socket.addEventListener("open", onOpen);
      socket.addEventListener("error", onError);
      socket.addEventListener("close", onClose);
      cancelSignal.addEventListener("abort", onCancel, { once: true });
      if (socket.readyState === WS_OPEN) onOpen();
    });
  }

  private continuationDelta(
    transcript: readonly TranscriptMessage[],
    configKey: string,
  ): readonly TranscriptMessage[] | null {
    if (!this.lastResponseId || !this.sentPrefix || this.lastConfigKey !== configKey) return null;
    const prevLen = this.sentPrefix.length;
    // Expect `[...sentPrefix, assistantReply, ...newItems]` with at least one new non-assistant item.
    if (transcript.length <= prevLen + 1) return null;
    for (let i = 0; i < prevLen; i++) {
      if (transcript[i] !== this.sentPrefix[i]) return null;
    }
    if (transcript[prevLen]?.role !== "assistant") return null;
    const delta = transcript.slice(prevLen + 1);
    if (delta.length === 0 || delta.some((message) => message.role === "assistant")) return null;
    return delta;
  }

  /**
   * Start a stream on this session (exclusive while it runs; a second stream
   * queues behind it). All cancellation triggers (request.signal abort,
   * session.close(), and iterator.return()) converge onto one per-stream
   * AbortController that synchronously interrupts owner waits, handshakes,
   * and frame reads, closes owned sockets, and releases ownership (LOCAL-013).
   */
  stream(
    request: ChatRequest,
    buildFullBody: (replayReasoning: boolean) => Record<string, unknown>,
    replayReasoning: boolean,
  ): ResponsesWsStream {
    const owner = {};
    const cancelController = new AbortController();
    const cancelSignal = cancelController.signal;

    const cancel = (): void => {
      // Abort the unified signal BEFORE closing anything so close/error/catch
      // handlers classify the shutdown as cancellation, never a transport
      // failure, and every pending wait (owner queue, handshake, frame read)
      // rejects at once.
      if (!cancelSignal.aborted) cancelController.abort();
      if (this.streamOwner === owner) {
        const connecting = this.connectingSocket;
        this.resetSocket();
        this.connectingSocket = null;
        if (connecting) {
          try {
            connecting.close(1000, "client reset");
          } catch {
            // Best-effort.
          }
        }
        this.releaseStream(owner);
      }
    };

    const cleanup = (): void => {
      request.signal?.removeEventListener("abort", cancel);
      this.closeController.signal.removeEventListener("abort", cancel);
    };

    if (this.closed || this.closeController.signal.aborted || request.signal?.aborted) {
      cancel();
    } else {
      request.signal?.addEventListener("abort", cancel, { once: true });
      this.closeController.signal.addEventListener("abort", cancel, { once: true });
    }

    const inner = this.runStream(owner, cancelSignal, cleanup, request, buildFullBody, replayReasoning);
    return new ResponsesWsStreamHandle(inner, cancelSignal, cancel, cleanup);
  }

  private async *runStream(
    owner: object,
    cancelSignal: AbortSignal,
    cleanup: () => void,
    request: ChatRequest,
    buildFullBody: (replayReasoning: boolean) => Record<string, unknown>,
    replayReasoning: boolean,
  ): AsyncGenerator<ModelEvent> {
    try {
      // Take exclusive stream ownership synchronously, before any socket work, so
      // two concurrent streams cannot both open sockets: the second queues until
      // the first releases. Acquisition uses the stream's unified cancelSignal so
      // abort(), close(), and return() all leave the queue immediately.
      while (this.streamOwner !== null) {
        if (this.closed || cancelSignal.aborted) throw abortError();
        await new Promise<void>((resolve, reject) => {
          const entry = {
            wake: () => {
              cancelSignal.removeEventListener("abort", onCancel);
              resolve();
            },
          };
          const onCancel = () => {
            const index = this.streamWaiters.indexOf(entry);
            if (index !== -1) this.streamWaiters.splice(index, 1);
            reject(abortError());
          };
          this.streamWaiters.push(entry);
          cancelSignal.addEventListener("abort", onCancel, { once: true });
        });
      }
      if (this.closed || cancelSignal.aborted) throw abortError();
      this.streamOwner = owner;
      yield* this.streamOwned(owner, cancelSignal, request, buildFullBody, replayReasoning);
    } finally {
      cleanup();
      this.releaseStream(owner);
    }
  }

  private releaseStream(owner: object): void {
    if (this.streamOwner !== owner) return;
    this.streamOwner = null;
    for (const entry of this.streamWaiters.splice(0)) entry.wake();
  }

  private ownsStream(owner: object): boolean {
    return this.streamOwner === owner;
  }

  private async *streamOwned(
    owner: object,
    cancelSignal: AbortSignal,
    request: ChatRequest,
    buildFullBody: (replayReasoning: boolean) => Record<string, unknown>,
    replayReasoning: boolean,
  ): AsyncGenerator<ModelEvent> {
    const url = responsesWsUrl(request.baseUrl);
    const transcript = request.transcript ?? [];
    const fullBody = buildFullBody(replayReasoning);
    // Strip HTTP-only `stream` flag for WebSocket `response.create`.
    const { stream: _stream, ...wsBase } = fullBody;
    const configKey = JSON.stringify({
      url,
      model: wsBase.model,
      effort: wsBase.reasoning,
      tools: wsBase.tools,
      toolChoice: wsBase.tool_choice,
      parallelToolCalls: wsBase.parallel_tool_calls,
      include: wsBase.include,
      promptCacheKey: wsBase.prompt_cache_key,
      replayReasoning,
    });

    const cancelled = (): boolean => this.closed || cancelSignal.aborted || !this.ownsStream(owner);

    let reconnectedAfterDrop = false;
    let retriedFullChain = false;

    for (;;) {
      if (cancelled()) throw abortError();
      const { socket, reused } = await this.ensureOpen(url, request.apiKey, cancelSignal, owner);
      // Recheck cancellation and ownership between the open event and this
      // continuation: never send on a cancelled stream or unowned socket.
      if (cancelled()) {
        if (this.ownsSocket(owner, socket)) this.resetSocket();
        throw abortError();
      }
      const delta = reused ? this.continuationDelta(transcript, configKey) : null;
      let payload: Record<string, unknown>;
      let usedContinuation = false;

      if (delta !== null && this.lastResponseId !== null) {
        const deltaInput: ResponsesItem[] = buildResponsesInput(delta, request.quirks, {
          replayReasoning,
          leadingSystemAsReminder: true,
        }).input;
        if (deltaInput.length > 0) {
          const { instructions: _instructions, input: _fullInput, ...rest } = wsBase;
          payload = {
            type: "response.create",
            ...rest,
            previous_response_id: this.lastResponseId,
            input: deltaInput,
          };
          usedContinuation = true;
        } else {
          this.resetChain();
          payload = { type: "response.create", ...wsBase };
        }
      } else {
        this.resetChain();
        payload = { type: "response.create", ...wsBase };
      }

      const reducer = new ResponsesEventReducer();
      let emitted = false;
      type Frame =
        | { readonly kind: "message"; readonly data: unknown }
        | { readonly kind: "closed"; readonly message: string };
      const queue: Frame[] = [];
      let wake: (() => void) | null = null;
      const enqueue = (frame: Frame) => {
        queue.push(frame);
        const fn = wake;
        wake = null;
        fn?.();
      };
      const onMessage = (event: { readonly data: unknown }) => enqueue({ kind: "message", data: event.data });
      const onError = () => enqueue({ kind: "closed", message: "The model endpoint dropped the WebSocket connection." });
      const onClose = (event: { readonly code?: number; readonly reason?: string }) => {
        const detail = event.reason ? ` (${event.code ?? 0}: ${event.reason})` : event.code ? ` (${event.code})` : "";
        enqueue({ kind: "closed", message: `The model endpoint closed the WebSocket connection${detail}.` });
      };

      socket.addEventListener("message", onMessage);
      socket.addEventListener("error", onError);
      socket.addEventListener("close", onClose);
      let terminalConsumed = false;

      try {
        // Serialize first, then recheck cancellation and ownership immediately
        // before sending: a payload whose toJSON() aborts the request, or a
        // cancellation that landed while the listeners were being attached,
        // must not leave a request pending on the socket.
        const wire = JSON.stringify(payload);
        if (cancelled()) {
          if (this.ownsSocket(owner, socket)) this.resetSocket();
          throw abortError();
        }
        try {
          socket.send(wire);
        } catch (cause) {
          if (this.ownsSocket(owner, socket)) this.resetSocket();
          if (cancelled()) throw abortError();
          if (reused && !reconnectedAfterDrop) {
            reconnectedAfterDrop = true;
            continue;
          }
          throw new ChatHttpError(
            `Could not send Responses WebSocket request: ${cause instanceof Error ? cause.message : String(cause)}`,
            null,
            false,
            true,
          );
        }

        let retryReason: "reconnect" | "full-chain" | null = null;

        while (reducer.finish === null) {
          if (cancelled()) {
            if (this.ownsSocket(owner, socket)) this.resetSocket();
            throw abortError();
          }
          if (queue.length === 0) {
            await new Promise<void>((resolve, reject) => {
              const onCancel = () => {
                wake = null;
                reject(abortError());
              };
              wake = () => {
                cancelSignal.removeEventListener("abort", onCancel);
                resolve();
              };
              if (cancelled()) {
                onCancel();
                return;
              }
              cancelSignal.addEventListener("abort", onCancel, { once: true });
            });
            // Cancellation wins over any buffered close frame triggered by it.
            if (cancelled()) {
              if (this.ownsSocket(owner, socket)) this.resetSocket();
              throw abortError();
            }
          }
          const frame = queue.shift()!;
          if (frame.kind === "closed") {
            if (this.ownsSocket(owner, socket)) this.resetSocket();
            if (reused && !emitted && !reconnectedAfterDrop) {
              reconnectedAfterDrop = true;
              retryReason = "reconnect";
              break;
            }
            throw new ChatHttpError(frame.message, null, false, true);
          }
          const text = await decodeSocketData(frame.data);
          if (cancelled()) {
            if (this.ownsSocket(owner, socket)) this.resetSocket();
            throw abortError();
          }
          if (!text) continue;
          let event: Record<string, unknown> | null;
          try {
            event = asRecord(JSON.parse(text));
          } catch {
            continue;
          }
          if (!event) continue;

          try {
            const events = reducer.push(event);
            for (const modelEvent of events) {
              if (cancelled()) {
                if (this.ownsSocket(owner, socket)) this.resetSocket();
                throw abortError();
              }
              emitted = true;
              yield modelEvent;
            }
          } catch (error) {
            if (error instanceof ChatHttpError && !emitted) {
              if (error.errorCode === "previous_response_not_found" && usedContinuation && !retriedFullChain) {
                if (this.ownsStream(owner)) this.resetChain();
                retriedFullChain = true;
                retryReason = "full-chain";
                break;
              }
              if (error.errorCode === "websocket_connection_limit_reached" && !reconnectedAfterDrop) {
                if (this.ownsSocket(owner, socket)) this.resetSocket();
                reconnectedAfterDrop = true;
                retryReason = "reconnect";
                break;
              }
            }
            if (this.ownsStream(owner)) this.resetChain();
            throw error;
          }
        }

        // The while loop only falls through on a terminal response frame; every
        // break (retry, error, abort) leaves terminalConsumed false.
        terminalConsumed = reducer.finish !== null;

        if (retryReason !== null) continue;

        // A cancellation that raced the terminal frame must not deliver usage
        // or finish, and must not record the continuation chain for a dead stream.
        if (cancelled()) {
          if (this.ownsStream(owner)) this.resetChain();
          throw abortError();
        }

        if (reducer.completed && reducer.responseId !== null) {
          // Continuation writes are conditional on ownership: a stream that lost
          // its socket must not record a chain it cannot continue.
          if (this.ownsSocket(owner, socket)) {
            this.lastResponseId = reducer.responseId;
            this.sentPrefix = transcript.slice();
            this.lastConfigKey = configKey;
          } else if (this.ownsStream(owner)) {
            this.resetChain();
          }
        } else if (this.ownsStream(owner)) {
          this.resetChain();
        }
        if (reducer.usage) {
          yield { type: "usage", usage: reducer.usage };
          // Recheck after resuming from `usage`: an abort between `usage` and
          // `finish` must never deliver a trailing `finish` event (LOCAL-013).
          if (cancelled()) {
            if (this.ownsStream(owner)) this.resetChain();
            throw abortError();
          }
        }
        yield { type: "finish", reason: reducer.finish! };
        return;
      } finally {
        socket.removeEventListener("message", onMessage);
        socket.removeEventListener("error", onError);
        socket.removeEventListener("close", onClose);
        if (!terminalConsumed && this.ownsSocket(owner, socket)) this.resetSocket();
      }
    }
  }
}
