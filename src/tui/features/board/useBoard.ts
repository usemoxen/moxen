import { useCallback, useEffect, useRef, useState } from "react";

import type { BoardIssueDetail, BoardIssueSummary, BoardProject, BoardTurnItem } from "../../../core/board/types.js";
import type { ClientApi } from "../../../server/api.js";

/** How often an open board asks whether anything changed: one tiny query. */
export const BOARD_POLL_MS = 2_000;

export interface BoardData {
  readonly projects: readonly BoardProject[];
  /** Every issue, closed ones included: the screens decide what to show. */
  readonly issues: readonly BoardIssueSummary[];
  readonly turn: readonly BoardTurnItem[];
  /** The open issue page's issue in full, when one is open. */
  readonly detail: BoardIssueDetail | null;
  readonly loading: boolean;
  readonly error: string | null;
  /** Read everything again now (after a write this client made). */
  readonly refresh: () => void;
}

/**
 * The Board's reads while it is open: projects, every issue, Your turn, and
 * the open issue in full. It asks for the board's head every couple of
 * seconds and reads again only when the head moved, so a quiet board costs
 * one small query per poll.
 */
export function useBoard(client: Pick<ClientApi, "query">, open: boolean, issueKey: string | null, pollMs = BOARD_POLL_MS): BoardData {
  const [projects, setProjects] = useState<readonly BoardProject[]>([]);
  const [issues, setIssues] = useState<readonly BoardIssueSummary[]>([]);
  const [turn, setTurn] = useState<readonly BoardTurnItem[]>([]);
  const [detail, setDetail] = useState<BoardIssueDetail | null>(null);
  const [loading, setLoading] = useState(true);
  const [error, setError] = useState<string | null>(null);
  const [generation, setGeneration] = useState(0);
  const head = useRef<number | null>(null);

  const refresh = useCallback(() => setGeneration((value) => value + 1), []);

  useEffect(() => {
    if (!open) return;
    let cancelled = false;
    Promise.all([
      client.query({ type: "board.projects" }),
      client.query({ type: "board.issues", includeClosed: true }),
      client.query({ type: "board.turn" }),
      client.query({ type: "board.head" }),
    ])
      .then(([nextProjects, nextIssues, nextTurn, nextHead]) => {
        if (cancelled) return;
        setProjects(nextProjects);
        setIssues(nextIssues);
        setTurn(nextTurn);
        head.current = nextHead.head;
        setError(null);
      })
      .catch((cause: unknown) => {
        if (!cancelled) setError(cause instanceof Error ? cause.message : String(cause));
      })
      .finally(() => {
        if (!cancelled) setLoading(false);
      });
    return () => {
      cancelled = true;
    };
  }, [client, open, generation]);

  useEffect(() => {
    if (!open || issueKey === null) {
      setDetail(null);
      return;
    }
    let cancelled = false;
    client
      .query({ type: "board.issue", issue: issueKey })
      .then((next) => {
        if (!cancelled) setDetail(next);
      })
      .catch((cause: unknown) => {
        if (!cancelled) setError(cause instanceof Error ? cause.message : String(cause));
      });
    return () => {
      cancelled = true;
    };
  }, [client, open, issueKey, generation]);

  useEffect(() => {
    if (!open) return;
    const timer = setInterval(() => {
      client
        .query({ type: "board.head" })
        .then((next) => {
          if (head.current !== null && next.head !== head.current) refresh();
        })
        .catch(() => undefined);
    }, pollMs);
    return () => clearInterval(timer);
  }, [client, open, pollMs, refresh]);

  return { projects, issues, turn, detail, loading, error, refresh };
}
