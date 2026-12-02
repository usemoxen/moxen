import type { StoreTransaction, ThreadStore } from "./store.js";

export type MutationStore = ThreadStore | StoreTransaction;
export type StoreSteps<T> = Generator<Promise<unknown>, T, unknown>;

/** Suspend for JSONL I/O; SQLite calls finish inline. */
export function* storeStep<T>(result: T | Promise<T>): StoreSteps<T> {
  return result instanceof Promise ? (yield result) as T : result;
}

/** Caller takes any thread locks first. JSONL keeps its existing write/effect order. */
export async function runStoreSteps<T>(store: ThreadStore, run: (io: MutationStore) => StoreSteps<T>): Promise<T> {
  if (store.transaction) {
    return store.transaction((tx) => {
      const result = run(tx).next();
      if (!result.done) {
        void result.value.catch(() => undefined);
        throw new Error("SQLite store mutation attempted to wait for asynchronous work.");
      }
      return result.value;
    });
  }
  const steps = run(store);
  let step = steps.next();
  while (!step.done) {
    let value: unknown;
    try {
      value = await step.value;
    } catch (error) {
      step = steps.throw(error);
      continue;
    }
    step = steps.next(value);
  }
  return step.value;
}

/** Never issue an in-process effect for SQLite data that may still roll back. */
export function afterStoreCommit(io: MutationStore, effect: () => void): void {
  if ("defer" in io) io.defer(effect);
  else effect();
}
