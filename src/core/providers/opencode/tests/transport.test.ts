import { describe, expect, it, vi } from "vitest";

import { OpenCode } from "@opencode/client";

import { LiveOpencodeServerConnection, SUBSCRIBE_READY_MS, isEmptyForkRefusal, isUnansweredRequest, newOpencodeMessageId, request } from "../transport.js";

describe("newOpencodeMessageId", () => {
  it("matches the server's msg_ + 12 hex + 14 base62 format", () => {
    for (let index = 0; index < 50; index += 1) {
      const id = newOpencodeMessageId();
      expect(id.startsWith("msg_")).toBe(true);
      expect(id).toMatch(/^msg_[0-9a-f]{12}[0-9A-Za-z]{14}$/);
    }
    const seen = new Set([newOpencodeMessageId(), newOpencodeMessageId(), newOpencodeMessageId()]);
    expect(seen.size).toBe(3);
  });
});

describe("request, when the server answers 503", () => {
  const unavailable = () => Object.assign(new Error("UnexpectedStatus"), { cause: { status: 503 } });

  it("tries a session setup call again, so the first message after the server was busy does not fail", async () => {
    let calls = 0;
    const result = await request(
      "session.create",
      async () => {
        calls += 1;
        if (calls < 3) throw unavailable();
        return "ses_1";
      },
      [0, 0, 0],
    );
    expect(result).toBe("ses_1");
    expect(calls).toBe(3);
  });

  it("gives up after its retries, with the 503 in the error", async () => {
    let calls = 0;
    await expect(
      request("session.create", async () => { calls += 1; throw unavailable(); }, [0, 0]),
    ).rejects.toThrow(/session\.create failed/);
    expect(calls).toBe(3);
  });

  it("never sends a prompt twice", async () => {
    let calls = 0;
    await expect(request("session.prompt", async () => { calls += 1; throw unavailable(); }, [0, 0])).rejects.toThrow();
    expect(calls).toBe(1);
  });
});

describe("an instruction entry write that failed (MXN-417)", () => {
  /** The real client over a scripted `fetch`, so the error shapes are the SDK's own. */
  async function failureOf(respond: () => Promise<Response>): Promise<unknown> {
    const client = OpenCode.make({ baseUrl: "http://127.0.0.1:1", fetch: respond as unknown as typeof fetch });
    const connection = new LiveOpencodeServerConnection("http://127.0.0.1:1", "2.0.0", true, client, null, "/repo", {});
    return await connection.setInstructions("ses_1", "moxen-usage-notice", "stop").then(
      () => { throw new Error("the write did not fail"); },
      (cause: unknown) => cause,
    );
  }
  const status = (code: number) => async () => new Response("{}", { status: code, headers: { "content-type": "application/json" } });

  it.each([
    { name: "a request that got no response", respond: async (): Promise<Response> => { throw new TypeError("fetch failed"); }, unanswered: true },
    { name: "a gateway timeout", respond: status(504), unanswered: true },
    { name: "a bad gateway", respond: status(502), unanswered: true },
    { name: "a refusal the server declares", respond: status(400), unanswered: false },
    { name: "a server without the route", respond: status(405), unanswered: false },
  ])("reads $name as unanswered: $unanswered", async ({ respond, unanswered }) => {
    expect(isUnansweredRequest(await failureOf(respond))).toBe(unanswered);
  });
});

describe("replacing a session (MXN-417)", () => {
  function over(respond: (url: string, method: string) => Response) {
    const fetched = async (input: string | URL | Request, init?: RequestInit) => respond(String(input), init?.method ?? "GET");
    const client = OpenCode.make({ baseUrl: "http://127.0.0.1:1", fetch: fetched as unknown as typeof fetch });
    return new LiveOpencodeServerConnection("http://127.0.0.1:1", "2.4.2", true, client, null, "/repo", {});
  }

  it("recognises the server's refusal to fork an empty session, and no other refusal", async () => {
    // The body OpenCode 2.4.2 answers `session.fork` with for a session that has no message.
    const refusal = (message: string) => () =>
      new Response(JSON.stringify({ _tag: "InvalidRequestError", message }), { status: 400, headers: { "content-type": "application/json" } });
    const failure = async (message: string) =>
      await over(refusal(message)).forkSession("ses_1").then(() => null, (cause: unknown) => cause);
    expect(isEmptyForkRefusal(await failure("Cannot fork empty session: ses_1."))).toBe(true);
    expect(isEmptyForkRefusal(await failure("Message not found: msg_1"))).toBe(false);
  });

  const json = (body: unknown) => new Response(JSON.stringify(body), { status: 200, headers: { "content-type": "application/json" } });
  const permissions = [{ action: "bash", resource: "*", effect: "deny" as const }];

  it("reads a session's permission rules and metadata, and creates a session with them", async () => {
    const bodies: unknown[] = [];
    const fetched = async (_input: string | URL | Request, init?: RequestInit) => {
      if (init?.method === "POST") bodies.push(JSON.parse(String(init.body)));
      return json({ data: { id: "ses_1", title: "Mine", agent: "build", model: { id: "m", providerID: "p" }, permissions, metadata: { a: 1 } } });
    };
    const client = OpenCode.make({ baseUrl: "http://127.0.0.1:1", fetch: fetched as unknown as typeof fetch });
    const connection = new LiveOpencodeServerConnection("http://127.0.0.1:1", "2.4.2", true, client, null, "/repo", {});
    expect(await connection.sessionSetup("ses_1")).toEqual({ title: "Mine", agent: "build", model: { providerID: "p", modelID: "m" }, permissions, metadata: { a: 1 } });
    await connection.createSession({ title: "Mine", permissions, metadata: { a: 1 } });
    expect(bodies[0]).toMatchObject({ title: "Mine", permissions, metadata: { a: 1 } });
  });

  it.each([
    { name: "rules in a shape it does not know", data: { id: "ses_1", permissions: { bash: "deny" } } },
    { name: "a rule with no effect", data: { id: "ses_1", permissions: [{ action: "bash", resource: "*" }] } },
    { name: "metadata that is not an object", data: { id: "ses_1", metadata: ["a"] } },
    { name: "no session", data: null },
  ])("refuses to read a session's settings from $name, rather than dropping them", async ({ data }) => {
    await expect(over(() => json({ data })).sessionSetup("ses_1")).rejects.toMatchObject({ code: "OPENCODE_REQUEST_FAILED" });
  });

  it("removes a session by its id", async () => {
    const requests: string[] = [];
    await over((url, method) => {
      requests.push(`${method} ${new URL(url).pathname}`);
      return new Response(null, { status: 204 });
    }).removeSession("ses_copy");
    expect(requests).toEqual(["DELETE /api/session/ses_copy"]);
  });
});

describe("subscribeEvents without a first frame", () => {
  it("rejects and aborts the subscription instead of reporting a stream that never delivers", async () => {
    vi.useFakeTimers();
    try {
      let aborted = false;
      const client = {
        event: {
          subscribe: ({ signal }: { signal: AbortSignal }) => {
            signal.addEventListener("abort", () => { aborted = true; });
            return {
              [Symbol.asyncIterator]: () => ({ next: () => new Promise<IteratorResult<never>>(() => {}) }),
            };
          },
        },
      };
      const connection = new LiveOpencodeServerConnection("http://127.0.0.1:1", "2.0.0", true, client as never, null, "/repo", {});
      const pending = connection.subscribeEvents({ signal: new AbortController().signal });
      // Attach before advancing: the rejection fires while the clock moves.
      const assertion = expect(pending).rejects.toMatchObject({ code: "OPENCODE_SUBSCRIBE_TIMEOUT" });
      await vi.advanceTimersByTimeAsync(SUBSCRIBE_READY_MS);
      await assertion;
      expect(aborted).toBe(true);
    } finally {
      vi.useRealTimers();
    }
  });
});
