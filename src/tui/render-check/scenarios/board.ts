import { act } from "react";
import type { TestRendererSetup } from "@opentui/core/testing";

import { fail } from "../helpers.js";

const pause = (ms: number): Promise<void> => act(async () => new Promise((resolve) => setTimeout(resolve, ms)));

async function settle(setup: TestRendererSetup, ms = 300): Promise<string> {
  await pause(ms);
  await setup.flush();
  return setup.captureCharFrame();
}

/**
 * Moxen Board (LOCAL-100) inside the app: Ctrl+G opens it over everything on
 * Your turn, 2 shows the List, Enter opens the selected issue's page, Esc
 * goes back to the List and Esc again leaves the board, with the composer as
 * it was. Leaves nothing open for the scenarios after it.
 */
export async function runBoard(setup: TestRendererSetup): Promise<void> {
  await act(async () => setup.mockInput.pressKey("g", { ctrl: true }));
  const turn = await settle(setup, 500);
  console.log("--- board (your turn) ---");
  console.log(turn);
  for (const text of ["1 Your turn 4", "WAITING FOR APPROVAL (1)", "MXN-377"]) {
    if (!turn.includes(text)) fail(`board Your turn does not show "${text}"`);
  }

  await act(async () => setup.mockInput.pressKey("2"));
  const list = await settle(setup);
  console.log("--- board (list) ---");
  console.log(list);
  for (const text of ["PICKED UP (3)", "▸ DONE (2)", "LATEST RUN"]) {
    if (!list.includes(text)) fail(`board List does not show "${text}"`);
  }
  // Typing into the board must not reach the composer underneath.
  if (list.includes("2█") || /│ *2 *│/u.test(list)) fail("a key pressed on the board reached the composer");

  await act(async () => setup.mockInput.pressEnter());
  const page = await settle(setup, 400);
  console.log("--- board (issue page) ---");
  console.log(page);
  for (const text of ["PROPERTIES", "RUNS (", "DESCRIPTION"]) {
    if (!page.includes(text)) fail(`board issue page does not show "${text}"`);
  }

  await act(async () => setup.mockInput.pressEscape());
  if (!(await settle(setup)).includes("PICKED UP (3)")) fail("esc on the issue page did not go back to the List");
  await act(async () => setup.mockInput.pressEscape());
  if ((await settle(setup)).includes("PICKED UP (3)")) fail("esc on the List did not close the board");
}
