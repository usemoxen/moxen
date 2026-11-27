/**
 * Push-driven OpenCode doubles: the fake server answers session calls from
 * a script and lets tests push SSE events on demand, so turn lifecycles
 * are deterministic (no real binaries, ports, or network).
 */
import type {
  EnsureOpencodeServerInput,
  OpencodeContextSettings,
  OpencodeFilePart,
  OpencodeMessage,
  OpencodeModelInfo,
  OpencodeModelLimit,
  OpencodeModelRef,
  OpencodeServerConnection,
  OpencodeSessionState,
  OpencodeSubscribedEvent,
  OpencodeTransport,
} from "../transport.js";
import type { RateLimitWindow } from "../../spi.js";
import { answerForForm, OpencodeEventTranslator } from "../translate.js";

export interface FakeOpencodeScript {
  readonly version?: string;
  readonly sessionID?: string;
  readonly messages?: ReadonlyArray<OpencodeMessage>;
  /** What `getSession` reports for a session that exists (agent/model it is already on). */
  readonly sessionState?: { readonly agent?: string; readonly model?: OpencodeModelRef };
  /** `model.list`. Unset: the list is unreadable, so the driver skips its model check. */
  readonly models?: ReadonlyArray<OpencodeModelInfo>;
  readonly failMethods?: Record<string, string>;
  /** The first this many servers started are dead on arrival: nothing answers at their address. */
  readonly unreachableServers?: number;
  /** Session ids `getSession` reports as gone (pruned, another machine). */
  readonly lostSessions?: readonly string[];
  /** Child session id → the session that started it (a `subagent` child's `parentID`). */
  readonly parents?: Record<string, string>;
  readonly commands?: ReadonlyArray<{ name: string; description: string | null; source: string | null; hints: readonly string[] }>;
  /** `model.list` limits, keyed `provider/model`. */
  readonly limits?: Record<string, OpencodeModelLimit>;
  readonly autoCompact?: boolean;
  /**
   * `false`: the server never confirms an interrupt (the driver's own timeout settles the turn).
   * `"immediately"`: the confirming event is delivered before the abort call returns.
   */
  readonly confirmInterrupts?: boolean | "immediately";
  /** Credential types `storedAuthTypes` reports (`integration.list`); unset: none. */
  readonly authTypes?: Record<string, string>;
  /** Inbox ids `cancelInbox` refuses (already delivered); `"*"` refuses every id. */
  readonly undeliverableInbox?: readonly string[];
  /** `compaction.buffer` from the server's config. */
  readonly buffer?: number | null;
  /** What `usageLimits` answers: OpenCode Go windows, or null for unknown. Unset: unknown. */
  readonly goUsage?: ReadonlyArray<RateLimitWindow> | null;
}

export class FakeOpencodeServerConnection implements OpencodeServerConnection {
  readonly url = "http://127.0.0.1:4096";
  readonly version: string;
  readonly external = false;
  readonly calls: Array<{ method: string; args: unknown }> = [];
  readonly subscribers: Array<(event: OpencodeSubscribedEvent) => void> = [];
  readonly aborted: string[] = [];
  disposed = false;
  /** Resolves when `kill()` is called: a spawned server's process exiting. */
  readonly closed: Promise<void>;
  private markClosed: () => void = () => undefined;
  /** Replaces the scripted `session.messages` answer mid-test. */
  messages: FakeOpencodeScript["messages"] | null = null;
  /** While set, `prompt` is recorded but does not return until it resolves: a send still in flight. */
  promptGate: Promise<void> | null = null;
  /** The real v2 → internal translation, for `pushRaw`. */
  readonly translator = new OpencodeEventTranslator();
  /** Set by `endStream`: every open subscription finishes, as a dropped SSE connection does. */
  private streamEnded = false;

  constructor(
    private readonly script: FakeOpencodeScript = {},
    /** Shared by a transport's servers, which keep sessions in one store: every fork gets its own id. */
    private readonly store: { forks: number } = { forks: 0 },
  ) {
    this.version = script.version ?? "2.0.19";
    this.closed = new Promise<void>((resolve) => {
      this.markClosed = resolve;
    });
  }

  /** The server process dies (the driver learns through `closed`). */
  kill(): void {
    this.markClosed();
  }

  /** Push one SSE event to every subscriber (resolves when delivered). */
  async push(event: OpencodeSubscribedEvent): Promise<void> {
    for (const subscriber of [...this.subscribers]) subscriber(event);
    await Promise.resolve();
  }

  /** Push a raw v2 event through the real translator, exactly as the live transport does. */
  async pushRaw(event: Record<string, unknown>): Promise<void> {
    for (const translated of this.translator.translate(event)) await this.push(translated);
  }

  /** End the event stream without the driver asking (a dropped connection). */
  endStream(): void {
    this.streamEnded = true;
    for (const subscriber of [...this.subscribers]) subscriber({ type: "stream.ended", properties: {} });
    this.subscribers.length = 0;
  }

  private failChecked(method: string): void {
    const failure = this.script.failMethods?.[method];
    if (failure) throw new Error(failure);
  }

  /** The title the fake server holds, and what a regeneration will give it. */
  title: string | null = null;
  regeneratedTitle = "Regenerated title";

  generated = "Because of the second step.";

  async generate(sessionID: string | null, prompt: string): Promise<string> {
    this.calls.push({ method: "session.generate", args: { sessionID, prompt } });
    this.failChecked("session.generate");
    return this.generated;
  }

  async generateText(prompt: string, model: OpencodeModelRef, _signal?: AbortSignal): Promise<string> {
    this.calls.push({ method: "generate.text", args: { prompt, model } });
    this.failChecked("generate.text");
    return this.generated;
  }

  async sessionTitle(sessionID: string): Promise<string | null> {
    this.calls.push({ method: "session.title", args: { sessionID } });
    return this.title;
  }

  async renameSession(sessionID: string, title: string): Promise<void> {
    this.calls.push({ method: "session.update", args: { sessionID, title } });
    this.title = title;
  }

  /** While set, `restrictSkills` fails: a copy's skill setup that does not go through. */
  restrictFailure: Error | null = null;

  async restrictSkills(sessionID: string, names: readonly string[]): Promise<void> {
    if (this.restrictFailure) throw this.restrictFailure;
    this.calls.push({ method: "session.update", args: { sessionID, permissions: names.map((resource) => ({ action: "skill", resource, effect: "deny" })) } });
  }

  async regenerateSessionTitle(sessionID: string): Promise<string | null> {
    this.calls.push({ method: "session.regenerateTitle", args: { sessionID } });
    this.title = this.regeneratedTitle;
    return this.title;
  }

  /** Set on a server that died unnoticed: every call to it fails as the client does with no one listening. */
  unreachable = false;

  private checkReachable(): void {
    if (this.unreachable) throw Object.assign(new Error("Transport: Unable to connect. Is the computer able to access the url?"), { reason: "Transport" });
  }

  async createSession(input: { title?: string }): Promise<OpencodeSessionState> {
    this.checkReachable();
    this.failChecked("session.create");
    this.calls.push({ method: "session.create", args: input });
    return { sessionID: this.nextSessionIDs.shift() ?? this.script.sessionID ?? "opencode-session-1" };
  }

  /** Ids the next `session.create` calls answer with, ahead of the scripted one. */
  nextSessionIDs: string[] = [];
  /** What `getSession` reports per session id, over the scripted state. */
  readonly sessionStates = new Map<string, {
    agent?: string;
    model?: OpencodeModelRef;
    permissions?: ReadonlyArray<{ action: string; resource: string; effect: "allow" | "deny" | "ask" }>;
    metadata?: Record<string, unknown>;
  }>();

  /** While set, the session's settings cannot be read. */
  setupFailure: Error | null = null;

  async sessionSetup(sessionID: string) {
    this.calls.push({ method: "session.setup", args: { sessionID } });
    if (this.setupFailure) throw this.setupFailure;
    return { title: this.title, ...this.script.sessionState, ...this.sessionStates.get(sessionID) };
  }

  async removeSession(sessionID: string): Promise<void> {
    if (this.disposed) throw new Error("Transport: this server is gone");
    this.calls.push({ method: "session.remove", args: { sessionID } });
  }

  async getSession(sessionID: string): Promise<OpencodeSessionState | null> {
    this.checkReachable();
    this.calls.push({ method: "session.get", args: { sessionID } });
    if (this.script.lostSessions?.includes(sessionID)) return null;
    const parentID = this.script.parents?.[sessionID];
    return { sessionID, ...(parentID ? { parentID } : {}), ...this.script.sessionState, ...this.sessionStates.get(sessionID) };
  }

  async addMcpServer(name: string, config: unknown): Promise<void> {
    // Recorded before failing, so a test can count retries.
    this.calls.push({ method: "mcp.add", args: { name, config } });
    this.failChecked("mcp.add");
  }

  async sessionMessages(sessionID: string, options?: { tail?: number }): Promise<ReadonlyArray<OpencodeMessage>> {
    this.calls.push({ method: "session.messages", args: { sessionID, ...options } });
    return this.messages ?? this.script.messages ?? [];
  }

  async sessionContext(sessionID: string): Promise<ReadonlyArray<OpencodeMessage>> {
    this.calls.push({ method: "session.context", args: { sessionID } });
    return this.messages ?? this.script.messages ?? [];
  }

  /** What `session.inbox.list` answers: the session's still-enqueued, undelivered work. Empty — the drained default — a session at rest. */
  inbox: ReadonlyArray<{ id: string; type: string }> = [];

  async sessionInbox(sessionID: string): Promise<ReadonlyArray<{ readonly id: string; readonly type: string }>> {
    this.calls.push({ method: "session.inbox.list", args: { sessionID } });
    this.failChecked("session.inbox.list");
    return this.inbox;
  }

  /** What `session.active` answers: whether the server still lists the session as running. False — the default — a session at rest. */
  active = false;

  async sessionActive(sessionID: string): Promise<boolean> {
    this.calls.push({ method: "session.active", args: { sessionID } });
    this.failChecked("session.active");
    return this.active;
  }

  async storedAuthTypes(): Promise<Record<string, string>> {
    this.calls.push({ method: "integration.list", args: {} });
    this.failChecked("integration.list");
    return { ...this.script.authTypes };
  }

  async cancelInbox(sessionID: string, inboxID: string): Promise<void> {
    this.calls.push({ method: "session.inbox.cancel", args: { sessionID, inboxID } });
    if (this.script.undeliverableInbox?.includes("*") || this.script.undeliverableInbox?.includes(inboxID)) throw new Error("not queued");
    this.translator.translate({ type: "session.inbox.cancelled", data: { sessionID, inboxID } });
  }

  async listCommands(): Promise<ReadonlyArray<{ name: string; description: string | null; source: string | null; hints: readonly string[] }>> {
    this.calls.push({ method: "command.list", args: {} });
    return this.script.commands ?? [];
  }

  async listModels(): Promise<ReadonlyArray<OpencodeModelInfo>> {
    this.calls.push({ method: "model.list", args: {} });
    if (!this.script.models) throw new Error("model.list unavailable");
    return this.script.models;
  }

  async usageLimits(): Promise<ReadonlyArray<RateLimitWindow> | null> {
    this.calls.push({ method: "usage.limits", args: {} });
    this.failChecked("usage.limits");
    return this.script.goUsage ?? null;
  }

  async contextSettings(): Promise<OpencodeContextSettings> {
    this.calls.push({ method: "model.list+config.get", args: {} });
    this.failChecked("config.providers");
    return {
      limits: new Map(Object.entries(this.script.limits ?? {})),
      autoCompact: this.script.autoCompact ?? true,
      buffer: this.script.buffer ?? null,
    };
  }

  async prompt(input: {
    sessionID: string;
    messageID?: string;
    text: string;
    files?: ReadonlyArray<OpencodeFilePart>;
  }): Promise<{ messageID: string }> {
    this.failChecked("session.prompt");
    this.calls.push({ method: "session.prompt", args: input });
    this.promptNotices.push({ sessionID: input.sessionID, notice: this.noticeOn(input.sessionID) });
    if (this.promptGate) await this.promptGate;
    // Like the real endpoint, the id is caller-assigned.
    return { messageID: input.messageID ?? "opencode-message-1" };
  }

  async switchModel(sessionID: string, model: OpencodeModelRef): Promise<void> {
    this.failChecked("session.switchModel");
    this.calls.push({ method: "session.switchModel", args: { sessionID, model } });
  }

  async switchAgent(sessionID: string, agent: string): Promise<void> {
    this.calls.push({ method: "session.switchAgent", args: { sessionID, agent } });
  }

  /** Each session's instruction entries as the server holds them: a write counts once it applied. */
  readonly instructionEntries = new Map<string, Map<string, string>>();
  /**
   * Parks a write after the server has it: it applies and answers when the returned promise resolves, and
   * a rejection is the request dying with it unapplied. Null lets the write through.
   */
  instructionGate: ((sessionID: string, key: string, value: string | null) => Promise<void> | null) | null = null;
  /** What `moxen-usage-notice` held on the prompted session as each prompt arrived. */
  readonly promptNotices: Array<{ sessionID: string; notice: string | null }> = [];

  noticeOn(sessionID: string): string | null {
    return this.instructionEntries.get(sessionID)?.get("moxen-usage-notice") ?? null;
  }

  applyInstruction(sessionID: string, key: string, value: string | null): void {
    const entries = this.instructionEntries.get(sessionID) ?? new Map<string, string>();
    if (value === null) entries.delete(key);
    else entries.set(key, value);
    this.instructionEntries.set(sessionID, entries);
  }

  async setInstructions(sessionID: string, key: string, value: string | null): Promise<void> {
    this.calls.push({ method: "session.instructions", args: { sessionID, key, value } });
    this.failChecked("session.instructions");
    const held = this.instructionGate?.(sessionID, key, value);
    if (held) await held;
    this.applyInstruction(sessionID, key, value);
  }

  async stopShell(shellID: string): Promise<void> {
    this.calls.push({ method: "shell.stop", args: { shellID } });
  }

  async abortSession(sessionID: string): Promise<void> {
    this.calls.push({ method: "session.abort", args: { sessionID } });
    this.aborted.push(sessionID);
    // The server confirms an interrupt with `session.execution.interrupted`, which
    // the translator reports as `session.interrupted` a moment after the call returns.
    // Through the real translator, so a still-queued inbox item shows as `pendingInbox`.
    const [confirmed] = this.translator.translate({
      type: "session.execution.interrupted",
      data: { sessionID, reason: "user" },
    }) as [OpencodeSubscribedEvent];
    if (this.script.confirmInterrupts === "immediately") await this.push(confirmed);
    else if (this.script.confirmInterrupts !== false) setTimeout(() => void this.push(confirmed), 5);
  }

  /** Sessions with no message: `session.fork` refuses them, in the words of the server's `ForkEmptyError`. */
  readonly emptySessions = new Set<string>();
  /** While set, a fork is made at once but its reply waits for this. */
  forkGate: Promise<void> | null = null;

  async forkSession(sessionID: string, messageID?: string): Promise<OpencodeSessionState> {
    this.failChecked("session.fork");
    this.calls.push({ method: "session.fork", args: { sessionID, messageID } });
    if (this.emptySessions.has(sessionID)) throw Object.assign(new Error(`Cannot fork empty session: ${sessionID}`), { name: "InvalidRequestError" });
    this.store.forks += 1;
    const forked = this.store.forks === 1 ? "opencode-session-fork" : `opencode-session-fork-${this.store.forks}`;
    // A fork copies the session's instruction entries as they are at that moment.
    this.instructionEntries.set(forked, new Map(this.instructionEntries.get(sessionID)));
    if (this.forkGate) await this.forkGate;
    return { sessionID: forked };
  }

  async summarizeSession(sessionID: string): Promise<void> {
    this.failChecked("session.summarize");
    this.calls.push({ method: "session.compact", args: { sessionID } });
  }

  async replyToPermission(sessionID: string, requestID: string, reply: "once" | "always" | "reject"): Promise<void> {
    this.calls.push({ method: "permission.reply", args: { sessionID, requestID, reply } });
  }

  async replyToQuestion(sessionID: string, requestID: string, answers: ReadonlyArray<ReadonlyArray<string>>): Promise<void> {
    const answer = answerForForm(this.translator.formFields(requestID) ?? [], answers);
    this.calls.push({ method: "session.form.reply", args: { sessionID, requestID, answers, answer } });
  }

  async rejectQuestion(sessionID: string, requestID: string): Promise<void> {
    this.calls.push({ method: "session.form.cancel", args: { sessionID, requestID } });
  }

  async subscribeEvents(input: { signal: AbortSignal }): Promise<{ stream: AsyncIterable<OpencodeSubscribedEvent> }> {
    this.calls.push({ method: "event.subscribe", args: {} });
    this.streamEnded = false;
    const subscribers = this.subscribers;
    const signal = input.signal;
    const ended = (): boolean => this.streamEnded;
    return {
      stream: {
        [Symbol.asyncIterator](): AsyncIterator<OpencodeSubscribedEvent> {
          const pending: OpencodeSubscribedEvent[] = [];
          let resolveNext: (() => void) | null = null;
          const subscriber = (event: OpencodeSubscribedEvent): void => {
            pending.push(event);
            resolveNext?.();
            resolveNext = null;
          };
          subscribers.push(subscriber);
          return {
            async next(): Promise<IteratorResult<OpencodeSubscribedEvent>> {
              for (;;) {
                if (signal.aborted) return { done: true, value: undefined };
                const next = pending.shift();
                if (next?.type === "stream.ended") return { done: true, value: undefined };
                if (next) return { done: false, value: next };
                if (ended()) return { done: true, value: undefined };
                await new Promise<void>((resolve) => {
                  resolveNext = resolve;
                  if (signal.aborted) resolve();
                });
              }
            },
          };
        },
      },
    };
  }

  async dispose(): Promise<void> {
    this.disposed = true;
  }

  callsTo(method: string): Array<{ method: string; args: unknown }> {
    return this.calls.filter((call) => call.method === method);
  }
}

export class FakeOpencodeTransport implements OpencodeTransport {
  readonly servers: FakeOpencodeServerConnection[] = [];
  readonly ensureCalls: EnsureOpencodeServerInput[] = [];

  private readonly store = { forks: 0 };

  constructor(private readonly script: FakeOpencodeScript = {}) {}

  async ensureServer(input: EnsureOpencodeServerInput): Promise<OpencodeServerConnection> {
    this.ensureCalls.push(input);
    const failure = this.script.failMethods?.["ensureServer"];
    if (failure) throw new Error(failure);
    const server = new FakeOpencodeServerConnection(this.script, this.store);
    server.unreachable = this.servers.length < (this.script.unreachableServers ?? 0);
    this.servers.push(server);
    return server;
  }
}
