import { describe, expect, it } from "vitest";

import { describeActivity } from "../activity.js";

import { applyThreadFrame, emptyThreadState, isQuestionToolActivity, latestPlan, pendingPermissionRequests, pendingUserInputRequests, resumeCompactionKey, shouldOfferResumeCompaction, timeline } from "../thread.js";

function messageSent(messageId: string, text: string, streaming: boolean) {
  return {
    kind: "event",
    event: {
      type: "thread.message-sent",
      payload: {
        messageId,
        role: "assistant",
        text,
        turnId: "turn-1",
        streaming,
        createdAt: "2026-09-15T00:20:00.000Z",
        updatedAt: "2026-09-15T00:20:00.000Z",
      },
    },
  };
}

describe("applyThreadFrame message streaming", () => {
  it("appends deltas while streaming and keeps text on the empty close", () => {
    let state = emptyThreadState();
    state = applyThreadFrame(state, messageSent("m1", "Hello ", true));
    state = applyThreadFrame(state, messageSent("m1", "world", true));
    expect(state.messages).toHaveLength(1);
    expect(state.messages[0]?.text).toBe("Hello world");
    expect(state.messages[0]?.streaming).toBe(true);

    // The completion event carries empty text; the accumulated reply survives.
    state = applyThreadFrame(state, messageSent("m1", "", false));
    expect(state.messages[0]?.text).toBe("Hello world");
    expect(state.messages[0]?.streaming).toBe(false);
  });

  it("replaces text when a completed message carries a full body", () => {
    let state = emptyThreadState();
    state = applyThreadFrame(state, messageSent("m1", "stale", false));
    state = applyThreadFrame(state, messageSent("m1", "fresh", false));
    expect(state.messages[0]?.text).toBe("fresh");
  });
});

describe("answer-panel replies in the conversation", () => {
  const at = (second: number) => `2026-10-31T12:00:0${second}.000Z`;
  const message = (id: string, text: string, second: number, extra = {}) => ({ id, role: "user" as const, text, turnId: "reply-turn", streaming: false, createdAt: at(second), updatedAt: at(second), ...extra });

  it("hides internal replies received live while keeping assistant continuations and ordinary quoted prompts", () => {
    let state = emptyThreadState();
    for (const item of [message("prompt", "> Which images?\n\nAn ordinary quoted prompt", 0), message("reply", "> Which images?\n\nRecent only", 2, { origin: "question-answer" }), message("continuation", "Research result.", 3, { role: "assistant" })]) {
      state = applyThreadFrame(state, { kind: "event", event: { type: "thread.message-sent", payload: item } });
    }
    expect(state.messages).toHaveLength(3);
    expect(timeline(state).filter((entry) => entry.kind === "user" || entry.kind === "assistant").map((entry) => entry.id)).toEqual(["prompt", "continuation"]);
  });

  it.each([false, true])("hides a previously stored untagged reply only when its async question was answered (resolved=%s)", (answered) => {
    const state = emptyThreadState();
    state.messages = [message("ordinary", "> Which images?\n\nBefore the question", 0), message("old-reply", "> Which images?\n\nRecent only\n\n> Keep text?\n\nYes", 2), message("later", "> Which images?\n\nA later prompt", 4)];
    state.activities = [{ id: "asked", kind: "user-input.requested", tone: "info", summary: "Question", turnId: "asking-turn", createdAt: at(1), payload: { requestId: "async-images", delivery: "async", questions: [{ question: "Which images?" }, { question: "Keep text?" }] } }];
    if (answered) state.activities.push({ id: "resolved", kind: "user-input.resolved", tone: "info", summary: "Question answered", turnId: "asking-turn", createdAt: at(3), payload: { requestId: "async-images", delivery: "async" } });
    expect(timeline(state).filter((entry) => entry.kind === "user" || entry.kind === "assistant").map((entry) => entry.id)).toEqual(answered ? ["ordinary", "later"] : ["ordinary", "old-reply", "later"]);
  });
});

describe("applyThreadFrame contextUsage", () => {
  it("decodes contextUsage off a provider-thread.updated event", () => {
    let state = emptyThreadState();
    state = applyThreadFrame(state, {
      kind: "event",
      event: {
        type: "provider-thread.updated",
        payload: {
          id: "pt_1",
          contextUsage: {
            usedTokens: 359_000,
            maxTokens: 1_000_000,
            totalProcessedTokens: 1_400_000,
            cachedInputTokens: 12_000,
            compactsAutomatically: true,
            autoCompactThreshold: 900_000,
            costUsd: 1.23,
          },
        },
      },
    });
    expect(state.contextUsage).toEqual({
      usedTokens: 359_000,
      maxTokens: 1_000_000,
      totalProcessedTokens: 1_400_000,
      cachedInputTokens: 12_000,
      compactsAutomatically: true,
      autoCompactThreshold: 900_000,
      costUsd: 1.23,
    });
    expect(state.unhandled).toEqual({});
  });

  it("ignores a payload missing usedTokens instead of throwing", () => {
    let state = emptyThreadState();
    state = applyThreadFrame(state, {
      kind: "event",
      event: { type: "provider-thread.updated", payload: { id: "pt_1", contextUsage: { maxTokens: 1_000_000 } } },
    });
    expect(state.contextUsage).toBeNull();
  });

  it("picks up contextUsage already present on resnapshot, nested or via providerThreads", () => {
    let state = emptyThreadState();
    state = applyThreadFrame(state, {
      kind: "snapshot",
      snapshot: {
        snapshotSequence: 1,
        thread: { id: "t1", contextUsage: { usedTokens: 10_000, maxTokens: 200_000, totalProcessedTokens: null } },
      },
    });
    expect(state.contextUsage).toEqual({
      usedTokens: 10_000,
      maxTokens: 200_000,
      totalProcessedTokens: null,
      cachedInputTokens: null,
      compactsAutomatically: null,
      autoCompactThreshold: null,
      costUsd: null,
    });

    let viaProviderThreads = emptyThreadState();
    viaProviderThreads = applyThreadFrame(viaProviderThreads, {
      kind: "snapshot",
      snapshot: {
        snapshotSequence: 1,
        thread: { id: "t1" },
        providerThreads: [{ id: "pt_1", contextUsage: { usedTokens: 5_000, maxTokens: null, totalProcessedTokens: null } }],
      },
    });
    expect(viaProviderThreads.contextUsage?.usedTokens).toBe(5_000);
  });

  // The real V1 wire never sends `provider-thread.updated`/`contextUsage` —
  // it reports usage as a `context-window.updated` *activity* instead
  // (confirmed against a live Claude thread's transcript). Without this
  // path `contextUsage` stayed null forever and the context-usage card
  // never appeared.
  const contextWindowActivity = (payload: Record<string, unknown>) => ({
    id: "cw1",
    kind: "context-window.updated",
    tone: "info",
    summary: "Context window updated",
    turnId: "turn-1",
    createdAt: "2026-09-17T05:20:51.000Z",
    payload,
  });

  it("decodes contextUsage off a live context-window.updated activity", () => {
    let state = emptyThreadState();
    state = applyThreadFrame(state, {
      kind: "event",
      event: {
        type: "thread.activity-appended",
        payload: {
          activity: contextWindowActivity({
            usedTokens: 431_553,
            lastUsedTokens: 431_553,
            totalProcessedTokens: 20_964_294,
            inputTokens: 431_544,
            outputTokens: 9,
            maxTokens: 1_000_000,
          }),
        },
      },
    });
    expect(state.contextUsage).toEqual({
      usedTokens: 431_553,
      maxTokens: 1_000_000,
      totalProcessedTokens: 20_964_294,
      cachedInputTokens: null,
      compactsAutomatically: null,
      autoCompactThreshold: null,
      costUsd: null,
    });
  });

  it("keeps the cache and auto-compact fields the turn runner records", () => {
    let state = emptyThreadState();
    state = applyThreadFrame(state, {
      kind: "snapshot",
      snapshot: {
        snapshotSequence: 1,
        thread: {
          id: "t1",
          activities: [
            contextWindowActivity({
              usedTokens: 431_553,
              maxTokens: 1_000_000,
              cachedInputTokens: 430_344,
              autoCompactThreshold: 920_000,
              compactsAutomatically: true,
            }),
          ],
        },
      },
    });
    expect(state.contextUsage).toMatchObject({
      cachedInputTokens: 430_344,
      autoCompactThreshold: 920_000,
      compactsAutomatically: true,
    });
  });

  it("decodes contextUsage off a context-window.updated activity on resnapshot", () => {
    let state = emptyThreadState();
    state = applyThreadFrame(state, {
      kind: "snapshot",
      snapshot: {
        snapshotSequence: 1,
        thread: {
          id: "t1",
          activities: [contextWindowActivity({ usedTokens: 173_555, maxTokens: 1_000_000, totalProcessedTokens: 4_336_196 })],
        },
      },
    });
    expect(state.contextUsage?.usedTokens).toBe(173_555);
  });
});

describe("timeline bookkeeping filtering", () => {
  it("hides context-window.updated and checkpoint.captured rows from the transcript", () => {
    let state = emptyThreadState();
    state = applyThreadFrame(
      state,
      snapshotWith({
        thread: {
          id: "t1",
          activities: [
            {
              id: "cw1",
              kind: "context-window.updated",
              tone: "info",
              summary: "Context window updated",
              turnId: "turn-1",
              createdAt: "2026-09-17T05:20:51.000Z",
              payload: { usedTokens: 1000, maxTokens: 1_000_000, totalProcessedTokens: null },
            },
            {
              id: "cp1",
              kind: "checkpoint.captured",
              tone: "info",
              summary: "Checkpoint captured",
              turnId: "turn-1",
              createdAt: "2026-09-17T05:20:51.000Z",
              payload: { turnCount: 5, status: "ready" },
            },
          ],
        },
      }),
    );
    expect(timeline(state)).toHaveLength(0);
  });

  it("hides AskUserQuestion tool echoes and user-input.resolved, keeping the requested question row", () => {
    let state = emptyThreadState();
    state = applyThreadFrame(
      state,
      snapshotWith({
        thread: {
          id: "t1",
          activities: [
            {
              id: "ask1",
              kind: "tool.completed",
              tone: "tool",
              summary: "Tool call",
              turnId: "turn-1",
              createdAt: "2026-09-17T05:20:51.000Z",
              payload: {
                itemType: "dynamic_tool_call",
                toolCallId: "toolu_ask1",
                status: "completed",
                title: "Tool call",
                detail: "AskUserQuestion: {}",
                data: { toolName: "AskUserQuestion", input: {} },
              },
            },
            {
              id: "req1",
              kind: "user-input.requested",
              tone: "info",
              summary: "User input requested",
              turnId: "turn-1",
              createdAt: "2026-09-17T05:20:52.000Z",
              payload: {
                requestId: "req_1",
                questions: [{ id: "q1", header: "Next", question: "What next?", options: [] }],
              },
            },
            {
              id: "res1",
              kind: "user-input.resolved",
              tone: "info",
              summary: "User input submitted",
              turnId: "turn-1",
              createdAt: "2026-09-17T05:20:53.000Z",
              payload: { requestId: "req_1", answers: {} },
            },
          ],
        },
      }),
    );
    expect(
      isQuestionToolActivity({
        id: "ask1",
        kind: "tool.completed",
        payload: {
          itemType: "dynamic_tool_call",
          data: { toolName: "AskUserQuestion" },
        },
      } as never),
    ).toBe(true);
    const entries = timeline(state);
    expect(entries).toHaveLength(1);
    expect(entries[0]?.activityKind).toBe("user-input.requested");
  });

  it("hides a plain steer.redelivered marker but shows one that lost images", () => {
    const marker = (id: string, payload: Record<string, unknown>) => ({
      id,
      kind: "steer.redelivered",
      tone: "info",
      summary: "Steer sent again as its own turn",
      turnId: "turn-2",
      createdAt: "2026-09-17T05:20:51.000Z",
      payload,
    });
    let state = emptyThreadState();
    state = applyThreadFrame(
      state,
      snapshotWith({
        thread: {
          id: "t1",
          activities: [
            marker("plain", { messageId: "m1" }),
            marker("loss", { messageId: "m2", imagesDropped: ["a.png"] }),
          ],
        },
      }),
    );
    const entries = timeline(state);
    expect(entries).toHaveLength(1);
    expect(entries[0]?.activityKind).toBe("steer.redelivered");
  });
});

function snapshotWith(thread: Record<string, unknown>) {
  const inner = (thread.thread as Record<string, unknown> | undefined) ?? thread;
  return { kind: "snapshot", snapshot: { snapshotSequence: 1, thread: inner } };
}

function planActivity(id: string, kind: string, extra: Record<string, unknown>) {
  return {
    id,
    tone: "tool",
    kind,
    summary: kind === "turn.plan.updated" ? "Plan updated" : "0 todos",
    turnId: "turn-1",
    createdAt: "2026-09-15T00:21:00.000Z",
    payload: extra,
  };
}

describe("timeline tool-call collapsing", () => {
  it("keeps what the started row knew when the result row names nothing", () => {
    // Verbatim ledger rows from a real Claude turn: the `tool_use` row
    // names the call and its input, the `tool_result` row carries only the
    // output. Replacing wholesale rendered a nameless "tool" card with the
    // file contents dumped into it instead of Read(note.txt).
    let state = emptyThreadState();
    state = applyThreadFrame(
      state,
      snapshotWith({
        thread: {
          id: "t1",
          activities: [
            {
              id: "a1",
              tone: "info",
              kind: "tool-call.started",
              summary: "Read /repo/note.txt",
              turnId: "turn-1",
              createdAt: "2026-09-22T07:34:01.000Z",
              payload: {
                itemType: "dynamic_tool_call",
                status: "inProgress",
                toolCallId: "toolu_1",
                title: "Read",
                data: { tool: "Read", state: { status: "inProgress", input: { file_path: "/repo/note.txt" } } },
              },
            },
            {
              id: "a2",
              tone: "info",
              kind: "tool-call.completed",
              summary: "tool",
              turnId: "turn-1",
              createdAt: "2026-09-22T07:34:03.000Z",
              payload: {
                itemType: "dynamic_tool_call",
                status: "completed",
                toolCallId: "toolu_1",
                title: "tool",
                detail: "1\thello from the tool test\n",
                data: { tool: "tool", state: { status: "completed", input: {}, output: "1\thello\n" } },
              },
            },
          ],
        },
      }),
    );
    const entries = timeline(state);
    expect(entries).toHaveLength(1);
    const view = describeActivity(entries[0]!.activity!);
    // Named and pathed from the first row, settled by the second.
    expect(view).toMatchObject({ kind: "read", path: "repo/note.txt", running: false });
    // The newest row still wins where it actually says something.
    expect(entries[0]!.activityKind).toBe("tool-call.completed");
  });

  it("lets a later row overwrite a value it genuinely updates", () => {
    let state = emptyThreadState();
    state = applyThreadFrame(
      state,
      snapshotWith({
        thread: {
          id: "t1",
          activities: [
            {
              id: "a1",
              tone: "info",
              kind: "tool-call.started",
              summary: "$ ls",
              turnId: "turn-1",
              createdAt: "2026-09-22T07:34:01.000Z",
              payload: {
                itemType: "command_execution",
                status: "inProgress",
                toolCallId: "call-1",
                title: "bash",
                data: { tool: "bash", state: { status: "inProgress", input: { command: "ls" } } },
              },
            },
            {
              id: "a2",
              tone: "info",
              kind: "tool-call.completed",
              summary: "$ ls -la",
              turnId: "turn-1",
              createdAt: "2026-09-22T07:34:03.000Z",
              payload: {
                itemType: "command_execution",
                status: "completed",
                toolCallId: "call-1",
                title: "bash",
                data: {
                  tool: "bash",
                  state: { status: "completed", input: { command: "ls -la" }, metadata: { exit: 2 } },
                },
              },
            },
          ],
        },
      }),
    );
    const view = describeActivity(timeline(state)[0]!.activity!);
    expect(view).toMatchObject({ kind: "command", command: "ls -la", exit: 2, failed: true, running: false });
  });

  it("updates one row when a call starts pending and starts again with its command", () => {
    // OpenCode emits a second `tool-call.started` when the call begins
    // running with its input. Both describe the same work, so the transcript
    // must show one row that gains the command, not two.
    const started = (id: string, summary: string, input: Record<string, unknown>) => ({
      id,
      tone: "tool",
      kind: "tool-call.started",
      summary,
      turnId: "turn-1",
      createdAt: "2026-11-05T10:00:00.000Z",
      payload: {
        itemType: "command_execution",
        status: "inProgress",
        toolCallId: "call-1",
        title: "shell",
        data: { tool: "shell", state: { status: "inProgress", input } },
      },
    });
    let state = emptyThreadState();
    state = applyThreadFrame(
      state,
      snapshotWith({
        thread: {
          id: "t1",
          activities: [
            started("a1", "$ shell", {}),
            started("a2", "$ bun run check:tui", { command: "bun run check:tui" }),
          ],
        },
      }),
    );
    const entries = timeline(state);
    expect(entries).toHaveLength(1);
    expect(describeActivity(entries[0]!.activity!)).toMatchObject({
      kind: "command",
      command: "bun run check:tui",
      running: true,
    });
  });

  it("follows a background OpenCode subagent call through its child's start and stop", () => {
    const call = {
      id: "a1",
      tone: "tool",
      kind: "tool-call.completed",
      summary: "subagent",
      turnId: "turn-1",
      createdAt: "2026-09-22T07:34:01.000Z",
      payload: {
        itemType: "dynamic_tool_call",
        status: "completed",
        toolCallId: "call_sub",
        title: "subagent",
        data: {
          tool: "subagent",
          state: {
            status: "completed",
            input: { agent: "explore", description: "Map auth", prompt: "…", background: true },
            output: '<subagent sessionID="ses_child" state="running">',
          },
        },
      },
    };
    const child = (id: string, status: string, createdAt: string) => ({
      id,
      tone: "info",
      kind: "subagent",
      summary: `explore ${status}`,
      turnId: "turn-1",
      createdAt,
      payload: { toolCallId: "subagent:ses_child", agentId: "ses_child", agentType: "explore", status },
    });
    const view = (activities: unknown[]) => {
      const state = applyThreadFrame(emptyThreadState(), snapshotWith({ thread: { id: "t1", activities } }));
      return describeActivity(timeline(state).find((entry) => entry.id === "a1")!.activity!);
    };
    expect(view([call])).toMatchObject({ kind: "agent", title: "explore", state: "sent to the background", running: false });
    expect(view([call, child("s1", "started", "2026-09-22T07:34:02.000Z")])).toMatchObject({ state: "working in the background", running: true });
    expect(
      view([call, child("s1", "started", "2026-09-22T07:34:02.000Z"), child("s2", "stopped", "2026-09-22T07:35:00.000Z")]),
    ).toMatchObject({ state: "finished", running: false });
  });
});

describe("a foreground OpenCode subagent call cut short", () => {
  const call = (stateExtra: Record<string, unknown>, output: string) => ({
    id: "a1",
    tone: "tool",
    kind: "tool-call.completed",
    summary: "subagent",
    turnId: "turn-1",
    createdAt: "2026-09-22T07:34:01.000Z",
    payload: {
      itemType: "dynamic_tool_call",
      status: "failed",
      toolCallId: "call_sub",
      title: "subagent",
      data: { tool: "subagent", state: { status: "failed", input: { agent: "general", description: "Sleep 30 seconds" }, output, ...stateExtra } },
    },
  });
  const view = (activity: unknown) => {
    const state = applyThreadFrame(emptyThreadState(), snapshotWith({ thread: { id: "t1", activities: [activity] } }));
    return describeActivity(timeline(state).find((entry) => entry.id === "a1")!.activity!);
  };
  it("reads stopped when the server says it was aborted, and failed when it really failed", () => {
    expect(view(call({ stopped: true }, "Step interrupted"))).toMatchObject({ kind: "agent", state: "stopped", running: false });
    expect(view(call({}, "Unable to start the subagent"))).toMatchObject({ kind: "agent", state: "failed" });
  });
  it("reads stopped when only the words say so", () => {
    expect(view(call({}, "The tool call was cancelled."))).toMatchObject({ state: "stopped" });
    expect(view(call({}, '<subagent sessionID="ses_c" state="cancelled">'))).toMatchObject({ state: "stopped" });
  });
});

describe("timeline lifecycle filtering", () => {
  it("keeps our own turn bookkeeping out of the transcript", () => {
    // These rows exist for `threads read`; their summaries are a prompt
    // already rendered as a user message and a raw turn id. Rendered, they
    // turned a two-message chat into "Worked for 4s - 2 steps".
    let state = emptyThreadState();
    state = applyThreadFrame(
      state,
      snapshotWith({
        thread: {
          id: "t1",
          activities: [
            { id: "a1", tone: "info", kind: "turn.started", summary: "Hey Claude!", turnId: "turn-1", createdAt: "2026-09-22T07:27:00.000Z" },
            { id: "a2", tone: "info", kind: "turn.completed", summary: "6e209178-793b-495f-b7a5-59ac362e00c6", turnId: "turn-1", createdAt: "2026-09-22T07:27:04.000Z" },
          ],
        },
      }),
    );
    expect(timeline(state)).toHaveLength(0);
  });

  it("keeps rows that carry real content", () => {
    let state = emptyThreadState();
    state = applyThreadFrame(
      state,
      snapshotWith({
        thread: {
          id: "t1",
          activities: [
            { id: "a1", tone: "info", kind: "handoff-note", summary: "Picked up from the CLI", turnId: "turn-1", createdAt: "2026-09-22T07:27:00.000Z" },
            { id: "a2", tone: "warn", kind: "turn.failed", summary: "Model not found: opencode/nope.", turnId: "turn-1", createdAt: "2026-09-22T07:27:04.000Z" },
          ],
        },
      }),
    );
    expect(timeline(state).map((entry) => entry.activityKind)).toEqual(["handoff-note", "turn.failed"]);
  });

  it("renders a recorded tool call as its own card", () => {
    let state = emptyThreadState();
    state = applyThreadFrame(
      state,
      snapshotWith({
        thread: {
          id: "t1",
          activities: [
            {
              id: "a1",
              tone: "info",
              kind: "tool-call.completed",
              summary: "$ git status",
              turnId: "turn-1",
              createdAt: "2026-09-22T07:27:01.000Z",
              payload: {
                itemType: "command_execution",
                status: "completed",
                toolCallId: "call-1",
                title: "bash",
                data: { tool: "bash", state: { status: "completed", input: { command: "git status" } } },
              },
            },
          ],
        },
      }),
    );
    const entries = timeline(state);
    expect(entries).toHaveLength(1);
    expect(entries[0]?.activityKind).toBe("tool-call.completed");
  });
});

describe("timeline plan filtering", () => {
  it("hides plan cards from the transcript but keeps the tasks panel fed", () => {
    let state = emptyThreadState();
    state = applyThreadFrame(
      state,
      snapshotWith({
        thread: {
          id: "t1",
          activities: [
            planActivity("p1", "turn.plan.updated", { plan: [{ step: "First", status: "inProgress" }] }),
            planActivity("p2", "tool.completed", {
              itemType: "dynamic_tool_call",
              toolCallId: "call-todo",
              status: "completed",
              title: "0 todos",
              data: { tool: "todowrite", state: { status: "completed", input: { todos: [] } } },
            }),
          ],
        },
      }),
    );
    expect(timeline(state)).toHaveLength(0);
    expect(latestPlan(state)?.items).toHaveLength(1);
  });

  it("hides Claude's Task tool calls, and loading them, like todowrite — the tasks panel shows the list", () => {
    // `planActivity` summarizes every row as "0 todos" — which the title
    // heuristic hides on its own — so these carry the wire's real summary.
    const call = (id: string, toolName: string, input: Record<string, unknown>) => ({
      ...planActivity(id, "tool.completed", {
        itemType: "dynamic_tool_call",
        toolCallId: `toolu_${id}`,
        status: "completed",
        title: "Tool call",
        detail: `${toolName}: ${JSON.stringify(input)}`,
        data: { toolName, input },
      }),
      summary: "Tool call",
    });
    let state = emptyThreadState();
    state = applyThreadFrame(
      state,
      snapshotWith({
        thread: {
          id: "t1",
          activities: [
            call("t1", "ToolSearch", { query: "select:TaskCreate,TaskUpdate" }),
            call("t2", "TaskCreate", { subject: "Todo 1", description: "…" }),
            call("t3", "TaskUpdate", { taskId: "1", status: "in_progress" }),
            call("t4", "TaskList", {}),
            call("t5", "TaskGet", { taskId: "1" }),
            planActivity("p1", "turn.plan.updated", { plan: [{ step: "Todo 1", status: "inProgress" }] }),
            // Loading other tools alongside still shows.
            call("t6", "ToolSearch", { query: "select:TaskCreate,WebFetch" }),
          ],
        },
      }),
    );
    const entries = timeline(state);
    expect(entries.map((entry) => entry.id)).toEqual(["t6"]);
    expect(latestPlan(state)?.items).toEqual([{ content: "Todo 1", status: "inProgress" }]);
  });

  it("hides stripped wire-shape todowrite rows by title", () => {
    let state = emptyThreadState();
    state = applyThreadFrame(
      state,
      snapshotWith({
        thread: {
          id: "t1",
          activities: [planActivity("p3", "tool.started", { itemType: "dynamic_tool_call", title: "todowrite", data: {} })],
        },
      }),
    );
    expect(timeline(state)).toHaveLength(0);
  });

  it("attaches checkpoint +/- counts to edit rows", () => {
    let state = emptyThreadState();
    state = applyThreadFrame(
      state,
      snapshotWith({
        thread: {
          id: "t1",
          activities: [
            {
              id: "e1",
              tone: "tool",
              kind: "tool.completed",
              summary: "src\\tui\\app.tsx",
              turnId: "turn-1",
              createdAt: "2026-09-15T00:22:00.000Z",
              payload: {
                itemType: "file_change",
                toolCallId: "call-edit",
                status: "completed",
                title: "src\\tui\\app.tsx",
                data: { files: [{ path: "C:/repo/src/tui/app.tsx" }] },
              },
            },
          ],
          checkpoints: [
            {
              turnId: "turn-1",
              checkpointTurnCount: 1,
              status: "ready",
              files: [{ path: "src/tui/app.tsx", kind: "modified", additions: 15, deletions: 3 }],
            },
          ],
        },
      }),
    );
    const entries = timeline(state);
    // One activity row plus the turn-diff summary row for the checkpoint.
    expect(entries).toHaveLength(2);
    expect(entries.find((entry) => entry.kind === "activity")?.editStats).toEqual({ added: 15, removed: 3 });
  });

  it("surfaces a proposed plan as its own timeline row", () => {
    let state = emptyThreadState();
    state = applyThreadFrame(
      state,
      snapshotWith({
        thread: {
          id: "t1",
          proposedPlans: [
            {
              id: "plan-1",
              turnId: "turn-1",
              planMarkdown: "## Plan\n\n- step one",
              implementedAt: null,
              implementationThreadId: null,
              createdAt: "2026-09-16T09:08:00.000Z",
              updatedAt: "2026-09-16T09:08:00.000Z",
            },
          ],
        },
      }),
    );
    const entries = timeline(state);
    expect(entries).toHaveLength(1);
    expect(entries[0]).toMatchObject({ kind: "proposed-plan", turnId: "turn-1" });
    expect(entries[0]?.proposedPlan?.planMarkdown).toBe("## Plan\n\n- step one");
  });

  it("upserts a plan delivered as a live event by its shape, not a fixed event type", () => {
    let state = emptyThreadState();
    state = applyThreadFrame(state, {
      kind: "event",
      event: {
        type: "thread.proposed-plan-set",
        payload: {
          id: "plan-1",
          turnId: "turn-1",
          planMarkdown: "draft",
          createdAt: "2026-09-16T09:08:00.000Z",
          updatedAt: "2026-09-16T09:08:00.000Z",
        },
      },
    });
    expect(state.proposedPlans).toHaveLength(1);
    state = applyThreadFrame(state, {
      kind: "event",
      event: {
        type: "thread.proposed-plan-set",
        payload: {
          id: "plan-1",
          turnId: "turn-1",
          planMarkdown: "revised",
          createdAt: "2026-09-16T09:08:00.000Z",
          updatedAt: "2026-09-16T09:09:00.000Z",
        },
      },
    });
    expect(state.proposedPlans).toHaveLength(1);
    expect(state.proposedPlans[0]?.planMarkdown).toBe("revised");
  });
});

describe("pendingUserInputRequests", () => {
  const requestedActivity = (requestId: string, id = "a1") => ({
    id,
    kind: "user-input.requested",
    tone: "info",
    summary: "User input requested",
    turnId: "turn-1",
    createdAt: "2026-09-16T09:00:00.000Z",
    payload: {
      requestId,
      questions: [
        {
          id: "q1",
          header: "Next",
          question: "What next?",
          multiSelect: false,
          options: [
            { label: "A", description: "first" },
            { label: "B", description: "second", value: "b-val" },
          ],
        },
      ],
    },
  });

  const resolvedActivity = (requestId: string) => ({
    id: "a2",
    kind: "user-input.resolved",
    tone: "info",
    summary: "User input submitted",
    turnId: "turn-1",
    createdAt: "2026-09-16T09:01:00.000Z",
    payload: { requestId, answers: { q1: "A" } },
  });

  const withActivities = (activities: unknown[]) => ({
    kind: "snapshot",
    snapshot: {
      snapshotSequence: 1,
      thread: {
        id: "t1",
        messages: [],
        activities,
        checkpoints: [],
        proposedPlans: [],
        session: null,
      },
    },
  });

  it("returns requested questions with options until resolved", () => {
    let state = emptyThreadState();
    state = applyThreadFrame(state, withActivities([requestedActivity("que_1")]));
    const pending = pendingUserInputRequests(state);
    expect(pending).toHaveLength(1);
    expect(pending[0]?.requestId).toBe("que_1");
    expect(pending[0]?.questions[0]).toMatchObject({ id: "q1", header: "Next", multiSelect: false });
    expect(pending[0]?.questions[0]?.options).toEqual([
      { label: "A", description: "first", value: null, preview: null },
      { label: "B", description: "second", value: "b-val", preview: null },
    ]);
    state = applyThreadFrame(
      state,
      withActivities([requestedActivity("que_1"), resolvedActivity("que_1")]),
    );
    expect(pendingUserInputRequests(state)).toHaveLength(0);
  });

  it("keeps other requests when one resolves", () => {
    let state = emptyThreadState();
    state = applyThreadFrame(
      state,
      withActivities([requestedActivity("que_1"), requestedActivity("que_2", "a3"), resolvedActivity("que_1")]),
    );
    expect(pendingUserInputRequests(state).map((request) => request.requestId)).toEqual(["que_2"]);
  });

  it("drops malformed requests without input", () => {
    let state = emptyThreadState();
    state = applyThreadFrame(
      state,
      withActivities([
        {
          id: "a9",
          kind: "user-input.requested",
          tone: "info",
          summary: "User input requested",
          turnId: "turn-1",
          createdAt: "2026-09-16T09:00:00.000Z",
          payload: { requestId: "que_x", questions: [{ id: "q1" }] },
        },
      ]),
    );
    expect(pendingUserInputRequests(state)).toHaveLength(0);
  });
});

describe("shouldOfferResumeCompaction", () => {
  // Mirrors the desktop rule: Claude only, >= 100k tokens, snapshot >= 70
  // minutes stale. Builds state through the same snapshot path the live
  // subscription uses so the timestamp wiring is covered too.
  function stateWithWindow(usedTokens: number, createdAt: string) {
    let state = emptyThreadState();
    state = applyThreadFrame(state, {
      kind: "snapshot",
      snapshot: {
        snapshotSequence: 1,
        thread: {
          id: "t1",
          activities: [
            {
              id: "cw1",
              kind: "context-window.updated",
              tone: "info",
              summary: "Context window updated",
              turnId: "turn-1",
              createdAt,
              payload: { usedTokens, maxTokens: 1_000_000, totalProcessedTokens: null },
            },
          ],
        },
      },
    });
    return state;
  }

  const now = Date.parse("2026-09-17T06:00:00.000Z");

  it("offers resume compaction for a stale Claude snapshot over 100k tokens", () => {
    const state = stateWithWindow(431_553, "2026-09-17T04:40:00.000Z");
    expect(shouldOfferResumeCompaction(state, "claudeAgent", now)).toBe(true);
    expect(resumeCompactionKey(state)).toBe("t1:2026-09-17T04:40:00.000Z");
  });

  it("stays quiet for fresh snapshots, small windows, and other providers", () => {
    const fresh = stateWithWindow(431_553, "2026-09-17T05:50:00.000Z");
    expect(shouldOfferResumeCompaction(fresh, "claudeAgent", now)).toBe(false);
    const small = stateWithWindow(50_000, "2026-09-17T04:00:00.000Z");
    expect(shouldOfferResumeCompaction(small, "claudeAgent", now)).toBe(false);
    const stale = stateWithWindow(431_553, "2026-09-17T04:40:00.000Z");
    expect(shouldOfferResumeCompaction(stale, "codex", now)).toBe(false);
    expect(shouldOfferResumeCompaction(emptyThreadState(), "claudeAgent", now)).toBe(false);
  });

  it("never offers it while a turn is running, however old the reading", () => {
    const stale = stateWithWindow(431_553, "2026-09-17T04:40:00.000Z");
    const running = { ...stale, session: { ...(stale.session ?? {}), status: "running" } } as typeof stale;
    expect(shouldOfferResumeCompaction(running, "claudeAgent", now)).toBe(false);
  });
});

describe("pendingPermissionRequests", () => {
  const activity = (kind: string, requestId: string, extra: Record<string, unknown> = {}) => ({
    id: `${kind}-${requestId}`,
    kind,
    tone: "info",
    summary: kind,
    turnId: "turn-1",
    createdAt: "2026-09-16T09:00:00.000Z",
    payload: { requestId, toolName: "Bash", ...extra },
  });
  const stateWith = (activities: unknown[]) =>
    applyThreadFrame(emptyThreadState(), {
      kind: "snapshot",
      snapshot: {
        snapshotSequence: 1,
        thread: { id: "t1", messages: [], activities, checkpoints: [], proposedPlans: [], session: null },
      },
    });

  it("returns open approvals with what the prompt shows, until resolved", () => {
    const open = stateWith([
      activity("permission.requested", "p1", { classification: "command-execution", detail: "ls", description: "List" }),
      activity("permission.requested", "p2"),
      activity("permission.resolved", "p1", { behavior: "allow" }),
    ]);
    expect(pendingPermissionRequests(open)).toEqual([
      { requestId: "p2", toolName: "Bash", classification: null, detail: null, description: null },
    ]);
    const first = stateWith([activity("permission.requested", "p1", { classification: "command-execution", detail: "ls", description: "List" })]);
    expect(pendingPermissionRequests(first)[0]).toEqual({
      requestId: "p1",
      toolName: "Bash",
      classification: "command-execution",
      detail: "ls",
      description: "List",
    });
  });
});

describe("Antigravity update_steps checklist projection", () => {
  it("extracts tasks from historical update_steps tool calls and hides them from the transcript", () => {
    const state = applyThreadFrame(
      emptyThreadState(),
      snapshotWith({
        id: "t1",
        activities: [
          {
            id: "a1",
            tone: "tool",
            kind: "tool-call.completed",
            summary: "update_steps",
            turnId: "turn-1",
            createdAt: "2026-12-06T12:00:00.000Z",
            payload: {
              itemType: "dynamic_tool_call",
              status: "completed",
              toolCallId: "call_1",
              title: "update_steps",
              data: {
                tool: "update_steps",
                state: {
                  status: "completed",
                  input: {
                    steps: [
                      { title: "Inspect driver", status: "done" },
                      { title: "Wire tasks panel", status: "in_progress" },
                      { title: "Run tests", status: "pending" },
                    ],
                  },
                },
              },
            },
          },
        ],
      }),
    );

    expect(latestPlan(state)).toEqual({
      at: "2026-12-06T12:00:00.000Z",
      items: [
        { content: "Inspect driver", status: "completed" },
        { content: "Wire tasks panel", status: "in_progress" },
        { content: "Run tests", status: "pending" },
      ],
    });
    // Bookkeeping update_steps rows stay out of the chat timeline, like TodoWrite.
    expect(timeline(state)).toHaveLength(0);
  });
});
