/**
 * The slice of `bun:sqlite` the SQLite store uses.
 *
 * This repo does not depend on `bun-types`, so without a declaration `tsc`
 * cannot resolve the module at all. Declaring only the members we call keeps
 * the surface honest: add one here when the store starts using it, rather
 * than vendoring the whole runtime's types.
 */
declare module "bun:sqlite" {
  export type SQLQueryBindings =
    | string
    | number
    | bigint
    | boolean
    | null
    | Uint8Array
    | Readonly<Record<string, string | number | bigint | boolean | null | Uint8Array>>;

  export interface StatementResult {
    changes: number;
    lastInsertRowid: number | bigint;
  }

  export interface Statement<Row = Record<string, unknown>, Params extends readonly unknown[] = readonly unknown[]> {
    all(...params: Params): Row[];
    get(...params: Params): Row | null;
    run(...params: Params): StatementResult;
    /** Lazy rows, one at a time: how a bounded read (a capped `store sql`, a decode sweep) never holds them all. */
    iterate(...params: Params): IterableIterator<Row>;
  }

  export interface Transaction<Params extends readonly unknown[], Result> {
    (...params: Params): Result;
    deferred(...params: Params): Result;
    /** `BEGIN IMMEDIATE`: every write transaction in the store uses this. */
    immediate(...params: Params): Result;
    exclusive(...params: Params): Result;
  }

  export interface DatabaseOptions {
    readonly?: boolean;
    create?: boolean;
    readwrite?: boolean;
    strict?: boolean;
    safeIntegers?: boolean;
  }

  export class Database {
    constructor(filename: string, options?: DatabaseOptions);
    query<Row = Record<string, unknown>, Params extends readonly unknown[] = readonly unknown[]>(sql: string): Statement<Row, Params>;
    exec(sql: string): void;
    readonly inTransaction: boolean;
    transaction<Params extends readonly unknown[], Result>(fn: (...params: Params) => Result): Transaction<Params, Result>;
    close(): void;
  }
}
