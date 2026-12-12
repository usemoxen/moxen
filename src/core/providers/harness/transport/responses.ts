/**
 * OpenAI Responses API over persistent WebSocket (when enabled for Sign in with
 * ChatGPT) or HTTP SSE, reduced to `ModelEvent`s. Requests are stateless
 * (`store: false`): over HTTP the whole conversation goes out each time with
 * sealed reasoning replayed; over WebSocket the connection retains in-memory
 * `previous_response_id` state so follow-up steps send only new items and keep
 * prompt-cache affinity.
 */
import { responsesUrl, supportsBedrockExplicitPromptCache } from "../profiles.js";
import { buildResponsesInput, responsesTools } from "../normalize-responses.js";
import type { ModelEvent } from "../types.js";
import { asRecord, ChatHttpError, failureFrom, sseData, type ChatRequest } from "./chat.js";
import { ResponsesEventReducer, ResponsesWsUpgradeError } from "./responses-ws.js";
import { CLOCK_TOOL, isPersistentEffort, PERSISTENT_REASONING } from "../persistent.js";

/** GPT-6.2 and later (6.2, 6.3, …, 7+) put top-level `instructions` after `input`, uncached, so static instructions go in a leading `developer` message instead. */
const DEVELOPER_INSTRUCTIONS_MODEL_RE = /(?:^|\.)gpt-(?:6\.(?:[2-9]|\d{2,})|(?:[7-9]|\d{2,})(?:\.\d+)?)(?:[.\-]|$)/i;

function usesDeveloperInstructions(request: ChatRequest): boolean {
  return request.quirks.chatgptOAuth || DEVELOPER_INSTRUCTIONS_MODEL_RE.test(request.model.trim());
}

export function responsesRequestBody(request: ChatRequest, replayReasoning = true): Record<string, unknown> {
  const { quirks } = request;
  const developerInstructions = usesDeveloperInstructions(request);
  const bedrockExplicitCache = !quirks.chatgptOAuth && supportsBedrockExplicitPromptCache(request.baseUrl, request.model);
  const { instructions, input } = buildResponsesInput(request.transcript ?? [], quirks, {
    replayReasoning,
    developerInstructions,
    bedrockExplicitCache,
  });
  const body: Record<string, unknown> = { model: request.model, input, stream: true, store: false };
  if (instructions !== "") body.instructions = instructions;
  if (request.promptCacheKey && request.promptCacheKey.trim() !== "") {
    body.prompt_cache_key = request.promptCacheKey.trim();
  }
  if (request.tools.length > 0) {
    body.tools = responsesTools(request.tools);
    if (!quirks.omitToolChoice) body.tool_choice = request.toolChoice ?? "auto";
    if (!quirks.parallelToolCalls) body.parallel_tool_calls = false;
  }
  if (!quirks.chatgptOAuth && request.maxTokens !== undefined) body.max_output_tokens = request.maxTokens;
  if (!quirks.chatgptOAuth && request.serviceTier !== undefined) body.service_tier = request.serviceTier;
  const persistent = quirks.sendReasoning && isPersistentEffort(request.effort);
  if (persistent) {
    // No fixed effort: a deadline, and the hosted clock the model reads it by, on every request of the turn.
    body.reasoning = { summary: "auto", experimental: PERSISTENT_REASONING };
    body.tools = [...(Array.isArray(body.tools) ? body.tools : []), { ...CLOCK_TOOL }];
    if (request.tools.length === 0 && !quirks.omitToolChoice) body.tool_choice = "auto";
    if (replayReasoning && quirks.reasoningReplay !== "none") body.include = ["reasoning.encrypted_content"];
  } else if (quirks.sendReasoning) {
    body.reasoning = { summary: "auto", ...(request.effort ? { effort: request.effort } : {}) };
    // Without the server keeping the conversation, the only way to give its reasoning back is the encrypted form.
    if (replayReasoning && quirks.reasoningReplay !== "none") body.include = ["reasoning.encrypted_content"];
  }
  const { sampling } = request;
  if (!quirks.chatgptOAuth) {
    if (sampling?.temperature !== undefined) body.temperature = sampling.temperature;
    if (sampling?.topP !== undefined) body.top_p = sampling.topP;
  }
  return body;
}

async function* onceHttp(request: ChatRequest, replayReasoning: boolean): AsyncGenerator<ModelEvent> {
  const doFetch = request.fetch ?? fetch;
  const headers: Record<string, string> = { "content-type": "application/json", accept: "text/event-stream" };
  if (request.apiKey) headers.authorization = `Bearer ${request.apiKey}`;
  let response: Response;
  try {
    response = await doFetch(responsesUrl(request.baseUrl), {
      method: "POST",
      headers,
      body: JSON.stringify(responsesRequestBody(request, replayReasoning)),
      ...(request.signal ? { signal: request.signal } : {}),
    });
  } catch (error) {
    if (request.signal?.aborted) throw error;
    throw new ChatHttpError(`Could not reach the model endpoint: ${(error as Error).message}`, null, false, true);
  }
  if (!response.ok) throw await failureFrom(response);
  if (!response.body) throw new ChatHttpError("The model endpoint sent no body.", response.status, false, true);

  const reducer = new ResponsesEventReducer();

  try {
    for await (const data of sseData(response.body)) {
      let event: Record<string, unknown> | null;
      try {
        event = asRecord(JSON.parse(data));
      } catch {
        continue;
      }
      if (!event) continue;
      for (const modelEvent of reducer.push(event)) yield modelEvent;
      if (reducer.finish !== null) break;
    }
  } catch (error) {
    if (request.signal?.aborted || error instanceof ChatHttpError) throw error;
    throw new ChatHttpError(`The model endpoint dropped the connection: ${(error as Error).message}`, null, false, true);
  }
  if (reducer.finish === null) throw new ChatHttpError("The model endpoint ended the stream before the reply was complete.", null, false, true);
  if (request.signal?.aborted) throw responsesAbortError();
  if (reducer.usage) {
    yield { type: "usage", usage: reducer.usage };
    if (request.signal?.aborted) throw responsesAbortError();
  }
  yield { type: "finish", reason: reducer.finish };
}

function responsesAbortError(): Error {
  const error = new Error("The operation was aborted.");
  error.name = "AbortError";
  return error;
}

async function* once(request: ChatRequest, replayReasoning: boolean): AsyncGenerator<ModelEvent> {
  const ws = request.responsesSession;
  const useWs =
    ws !== undefined &&
    !ws.isDisabled &&
    request.quirks.chatgptOAuth &&
    (!request.fetch || ws.hasCustomFactory);
  if (useWs) {
    try {
      yield* ws.stream(request, (replay) => responsesRequestBody(request, replay), replayReasoning);
      return;
    } catch (error) {
      if (!(error instanceof ResponsesWsUpgradeError)) throw error;
      // WebSocket upgrade unavailable on this endpoint/proxy: fall back cleanly to HTTP SSE.
    }
  }
  yield* onceHttp(request, replayReasoning);
}

const REASONING_REJECTED = /reasoning|encrypted|item.*not found|not persisted/i;

async function* runStreamResponses(request: ChatRequest): AsyncGenerator<ModelEvent> {
  const sentReasoning = (request.transcript ?? []).some((message) => message.role === "assistant" && (message.reasoningItems?.length ?? 0) > 0);
  if (!sentReasoning) {
    yield* once(request, true);
    return;
  }
  // If the server refuses the replayed reasoning (a different model wrote it, or the key changed), the conversation goes again without it.
  let first = true;
  try {
    for await (const event of once(request, true)) {
      first = false;
      yield event;
    }
  } catch (error) {
    if (first && error instanceof ChatHttpError && error.status === 400 && REASONING_REJECTED.test(error.message)) {
      yield* once(request, false);
      return;
    }
    throw error;
  }
}

/**
 * Stream OpenAI Responses API events over WebSocket or HTTP SSE.
 * Returns an iterator backed by a per-stream AbortController linked to
 * `request.signal` so `return()` interrupts any pending owner wait, handshake,
 * or frame read immediately instead of queueing behind an unresolved `next()`,
 * and `next()` never delivers a buffered frame after cancellation (LOCAL-013).
 */
export function streamResponses(request: ChatRequest): AsyncIterableIterator<ModelEvent> {
  const streamAbort = new AbortController();
  const signal = streamAbort.signal;
  const onParentAbort = (): void => {
    if (!signal.aborted) streamAbort.abort();
  };
  const cleanup = (): void => {
    request.signal?.removeEventListener("abort", onParentAbort);
  };
  if (request.signal?.aborted) {
    streamAbort.abort();
  } else {
    request.signal?.addEventListener("abort", onParentAbort, { once: true });
  }
  const inner = runStreamResponses({ ...request, signal });

  return {
    [Symbol.asyncIterator]() {
      return this;
    },
    async next(...args: [] | [undefined]): Promise<IteratorResult<ModelEvent, unknown>> {
      if (signal.aborted) {
        cleanup();
        void inner.return(undefined).catch(() => undefined);
        throw responsesAbortError();
      }
      try {
        const result = await inner.next(...args);
        if (result.done) {
          cleanup();
          return result;
        }
        if (signal.aborted) {
          cleanup();
          void inner.return(undefined).catch(() => undefined);
          throw responsesAbortError();
        }
        return result;
      } catch (error) {
        cleanup();
        throw error;
      }
    },
    async throw(error?: unknown): Promise<IteratorResult<ModelEvent, unknown>> {
      try {
        return await inner.throw(error);
      } finally {
        cleanup();
      }
    },
    async return(value?: unknown): Promise<IteratorResult<ModelEvent, unknown>> {
      if (!signal.aborted) streamAbort.abort();
      try {
        return await inner.return(value);
      } finally {
        cleanup();
      }
    },
  };
}
