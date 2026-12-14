/**
 * The one SQLite connection Board keeps, over `bun:sqlite` in production and
 * `node:sqlite` where the test suite runs under Node (LOCAL-098).
 *
 * Board uses positional `?` parameters only, plain numbers, strings and null,
 * and explicit `BEGIN IMMEDIATE` transactions, which both drivers treat the
 * same way. Nothing outside `core/board/` sees the driver.
 */
import { createRequire } from "node:module";

export type SqlValue = string | number | null;

export interface SqlRunResult {
  readonly changes: number;
}

export interface BoardSql {
  exec(sql: string): void;
  get<T>(sql: string, ...params: SqlValue[]): T | undefined;
  all<T>(sql: string, ...params: SqlValue[]): T[];
  run(sql: string, ...params: SqlValue[]): SqlRunResult;
  close(): void;
}

const requireRuntime = createRequire(import.meta.url);

export const underBun = typeof (process.versions as { bun?: string }).bun === "string";

/** Open (creating when absent) a SQLite file, or `:memory:`. */
export function openSql(file: string): BoardSql {
  return underBun ? openBun(file) : openNode(file);
}

function openBun(file: string): BoardSql {
  const { Database } = requireRuntime("bun:sqlite") as typeof import("bun:sqlite");
  const db = new Database(file, { create: true });
  return {
    exec: (sql) => db.exec(sql),
    get: <T>(sql: string, ...params: SqlValue[]) => (db.query(sql).get(...params) as T | null) ?? undefined,
    all: <T>(sql: string, ...params: SqlValue[]) => db.query(sql).all(...params) as T[],
    run: (sql, ...params) => ({ changes: db.query(sql).run(...params).changes }),
    close: () => db.close(),
  };
}

interface NodeStatement {
  get(...params: SqlValue[]): unknown;
  all(...params: SqlValue[]): unknown[];
  run(...params: SqlValue[]): { changes: number | bigint };
}

interface NodeDatabase {
  exec(sql: string): void;
  prepare(sql: string): NodeStatement;
  close(): void;
}

function openNode(file: string): BoardSql {
  const { DatabaseSync } = requireRuntime("node:sqlite") as { DatabaseSync: new (file: string) => NodeDatabase };
  const db = new DatabaseSync(file);
  // Statements are cached per SQL text: node:sqlite prepares on every call otherwise.
  const statements = new Map<string, NodeStatement>();
  const prepare = (sql: string): NodeStatement => {
    let statement = statements.get(sql);
    if (statement === undefined) {
      statement = db.prepare(sql);
      statements.set(sql, statement);
    }
    return statement;
  };
  // node:sqlite hands rows back with a null prototype; spread them into plain objects.
  const plain = <T>(row: unknown): T => ({ ...(row as object) }) as T;
  return {
    exec: (sql) => db.exec(sql),
    get: <T>(sql: string, ...params: SqlValue[]) => {
      const row = prepare(sql).get(...params);
      return row === undefined ? undefined : plain<T>(row);
    },
    all: <T>(sql: string, ...params: SqlValue[]) => prepare(sql).all(...params).map((row) => plain<T>(row)),
    run: (sql, ...params) => ({ changes: Number(prepare(sql).run(...params).changes) }),
    close: () => {
      statements.clear();
      db.close();
    },
  };
}
