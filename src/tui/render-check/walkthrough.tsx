import { runCodexMedia } from "./scenarios/codexMedia.js";
import { runThroughput } from "./scenarios/throughput.js";
import { runFileEdits } from "./scenarios/fileEdits.js";
import { runToolRejection } from "./scenarios/toolRejection.js";
import { runToolOutput } from "./scenarios/toolOutput.js";
import { runKnowledge } from "./scenarios/knowledge.js";
import { runTaskSummary } from "./scenarios/taskSummary.js";
import { runAsyncQuestions } from "./scenarios/asyncQuestions.js";
import { runAudioAttachments } from "./scenarios/audioAttachments.js";
import { runOverflowText } from "./scenarios/overflowText.js";
import { testRender } from "./testrender.js";

import { App, client } from "./fixtures.js";
import { runBootGate } from "./scenarios/bootGate.js";
import { runSidebarAndQuit } from "./scenarios/sidebarAndQuit.js";
import { runModelPicker } from "./scenarios/modelPicker.js";
import { runSidebarStability } from "./scenarios/sidebarStability.js";
import { runPermissions } from "./scenarios/permissions.js";
import { runDiffPanel } from "./scenarios/diffPanel.js";
import { runCommandPalette } from "./scenarios/commandPalette.js";
import { runContinueModal, runContinueModalBusy, runContinueModalLimited, runContinueModalRetry, runContinueModalSpanish, runContinueModalStale } from "./scenarios/continueModal.js";
import { runThreadSearch } from "./scenarios/threadSearch.js";
import { runMessageActions } from "./scenarios/messageActions.js";
import { runTimelineAndAnswers } from "./scenarios/timelineAndAnswers.js";
import { runToolApprovals } from "./scenarios/toolApprovals.js";
import { runWorkFoldGuards } from "./scenarios/workFoldGuards.js";
import { runSkillsAndContext } from "./scenarios/skillsAndContext.js";
import { runSidePanelButton } from "./scenarios/sidePanelButton.js";
import { runStatsModal } from "./scenarios/statsModal.js";
import { runBoard } from "./scenarios/board.js";
import { runActivityRows } from "./scenarios/activityRows.js";
import { runLifecycleRows } from "./scenarios/lifecycleRows.js";
import { runTurnModels, runWrapUpNotes } from "./scenarios/turnModels.js";
import { runBackgroundWork } from "./scenarios/backgroundWork.js";
import { runProviderInterruptions } from "./scenarios/providerInterruptions.js";
import { runQuestionPreview } from "./scenarios/questionPreview.js";
import { runComposerScrollbar } from "./scenarios/composerScrollbar.js";
import { runTasksPanel } from "./scenarios/tasksPanel.js";
import { runScheduleModal } from "./scenarios/scheduleModal.js";
import { runSidePanelTabs } from "./scenarios/sidePanelTabs.js";
import { runNoticeBanner } from "./scenarios/noticeBanner.js";
import { runProblems } from "./scenarios/problems.js";
import { runImageThumbs } from "./scenarios/imageThumbs.js";
import { runImageVisibility } from "./scenarios/imageVisibility.js";
import { runMessageCaching } from "./scenarios/messageCaching.js";
import { runMarkdownTables } from "./scenarios/markdownTables.js";
import { runPathChips } from "./scenarios/pathChips.js";
import { runTerminalVisibility } from "./scenarios/terminalVisibility.js";
import { runImageTokens } from "./scenarios/imageTokens.js";
import { runComposerSlots } from "./scenarios/composerSlots.js";
import { runPromptImprover } from "./scenarios/promptImprover.js";
import { runInteractionModes } from "./scenarios/interactionModes.js";
import { runSettingsCoverage } from "./scenarios/settingsCoverage.js";
import { runSettingsAndGit } from "./scenarios/settingsAndGit.js";
import { runAddProviderWizard } from "./scenarios/addProviderWizard.js";
import { runSettingsModelList, runSettingsSlider } from "./scenarios/settingsSlider.js";
import { runHarnessProfiles } from "./scenarios/harnessProfiles.js";
import { runMcpAccess } from "./scenarios/mcpAccess.js";
import { runSkillsManagement } from "./scenarios/skillsManagement.js";
import { runHandoffModels } from "./scenarios/handoffModels.js";
import { runModelPrices } from "./scenarios/modelPrices.js";
import { runSettingsSidebarScroll } from "./scenarios/settingsSidebarScroll.js";
import { runQueueAndSide } from "./scenarios/queueAndSide.js";
import { runSidebarTree } from "./scenarios/sidebarTree.js";
import { runSidebarSearch } from "./scenarios/sidebarSearch.js";
import { runRemoteAccess } from "./scenarios/remoteAccess.js";
import { runProtectThread } from "./scenarios/protectThread.js";
import { runThreadAffinity } from "./scenarios/threadAffinity.js";
import { runServerLink } from "./scenarios/serverLink.js";
import { runSpanish, runSpanishSettings } from "./scenarios/spanish.js";
import { registerSyntaxParsers } from "../../core/syntax/register.js";
import { runExperience } from "./scenarios/experience.js";
import { runUpdateScreen } from "./scenarios/updateScreen.js";
import { runSettingsMoxenUpdate } from "./scenarios/settingsMoxenUpdate.js";
import { runModalInput } from "./scenarios/modalInput.js";
import { runWorkQueueModal } from "./scenarios/workQueue.js";
import { runCancelAutoContinueModal } from "./scenarios/cancelAutoContinue.js";
import { runResearchRun } from "./scenarios/researchRun.js";
import { runNewThreadResearch } from "./scenarios/newThreadResearch.js";
import { runSendGate } from "./scenarios/sendGate.js";
import { runMemoryManager } from "./scenarios/memoryManager.js";
import { runInstructionUpdate } from "./scenarios/instructionUpdate.js";

/**
 * Snapshot harness: drives the app with a mock client, scripts input,
 * captures char frames. No live terminal needed.
 *
 * This is one continuous scripted walkthrough against a single shared
 * `setup` — every step depends on state left behind by the previous one, not
 * an independent test case — so it stays a strict sequence of `await`s in
 * original order, just split into feature-scoped scenario functions instead
 * of one 1300-line script. `bun src/tui/render-check.tsx` runs it.
 */

// Same vendored grammars the app registers in `index.tsx`, and for the same
// reason: before the first render, or command rows render unhighlighted.
export async function runWalkthrough(): Promise<void> {
  await registerSyntaxParsers();

  // `exitOnCtrlC` defaults true on the renderer itself (harmless in the real
  // app, which passes `false` in `index.tsx` so its own quit-confirm modal
  // gets the keypress) — without it here, the harness's own renderer would
  // tear itself down on the ctrl+c scenario below before the app ever saw it.
  const setup = await testRender(<App client={client} onQuit={() => {}} launchView="thread" />, {
    width: 140,
    // One row more than the composer's older, shorter footer needed: the composer is a row taller now.
    height: 27,
    exitOnCtrlC: false,
  });

  await runSidebarAndQuit(setup);
  await runModelPicker(setup);
  await runSidebarStability(setup);
  await runPermissions(setup);
  await runDiffPanel(setup);
  await runThreadSearch(setup);
  await runCommandPalette(setup);
  await runMessageActions(setup);
  await runTimelineAndAnswers(setup);
  await runToolApprovals(setup);
  await runWorkFoldGuards(setup);
  await runSkillsAndContext(setup);
  await runSidePanelButton(setup);
  await runStatsModal(setup);
  await runBoard(setup);
  await runActivityRows(setup);
  await runLifecycleRows(setup);
  await runBackgroundWork(setup);
  await runProviderInterruptions(setup);
  await runContinueModal();
  await runContinueModalLimited();
  await runContinueModalRetry();
  await runContinueModalBusy();
  await runContinueModalStale();
  await runContinueModalSpanish();
  // Independent render with its own deferred client (not part of the shared
  // walkthrough above): runs last so its extra renderer cannot perturb the
  // timing-sensitive assertions of the shared scenarios.
  await runBootGate();
  await runTurnModels();
  await runWrapUpNotes();
  await runQuestionPreview();
  await runComposerScrollbar();
  await runTasksPanel();
  await runSidePanelTabs();
  await runScheduleModal();
  await runSettingsAndGit();
  await runAddProviderWizard();
  await runSettingsSlider();
  await runSettingsModelList();
  await runHarnessProfiles();
  await runMcpAccess();
  await runSkillsManagement();
  await runHandoffModels();
  await runModelPrices();
  await runSettingsSidebarScroll();
  await runQueueAndSide();
  await runNoticeBanner();
  await runProblems();
  await runImageTokens();
  await runImageThumbs();
  await runImageVisibility();
  await runMessageCaching();
  await runMarkdownTables();
  await runTerminalVisibility();
  await runPathChips();
  await runInteractionModes();
  await runComposerSlots();
  await runPromptImprover();
  await runSidebarTree();
  await runSidebarSearch();
  await runRemoteAccess();
  await runSpanish();
  await runSpanishSettings();
  await runServerLink();
  await runSettingsCoverage();
  await runOverflowText();
  await runCodexMedia();
  await runThroughput();
  await runFileEdits();
  await runToolRejection();
  await runToolOutput();
  await runKnowledge();
  await runTaskSummary();
  await runAsyncQuestions();
  await runAudioAttachments();
  await runExperience();
  await runUpdateScreen();
  await runSettingsMoxenUpdate();
  await runModalInput();
  await runWorkQueueModal();
  await runCancelAutoContinueModal();
  await runResearchRun();
  await runNewThreadResearch();
  await runSendGate();
  await runMemoryManager();
  await runProtectThread();
  await runThreadAffinity();
  // Its own renderer, last: an extra one earlier perturbs the following
  // scenarios' timing-sensitive frames.
  await runInstructionUpdate();
}
