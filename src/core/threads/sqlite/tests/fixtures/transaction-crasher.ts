import { writeSync } from "node:fs";

import { SqliteThreadStore } from "../../store.js";

const [root, phase] = process.argv.slice(2);
const store = await SqliteThreadStore.open(root!);
const crash = (): void => {
  writeSync(1, phase!);
  process.kill(process.pid, "SIGKILL");
};
store.transaction((tx) => {
  const thread = tx.readThreadRecord("thread-2")!;
  tx.writeThreadRecord({ ...thread, title: "Committed title" });
  tx.appendLedger(thread.id, "messages", {
    id: "crash-message", threadId: thread.id, turnId: "crash-turn", role: "user", text: "Committed message", createdAt: store.nowIso(),
  });
  if (phase === "before-commit") crash();
  tx.defer(crash);
  tx.defer(() => { writeSync(1, "unreached effect"); });
});
