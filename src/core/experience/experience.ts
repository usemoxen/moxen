import { randomUUID } from "node:crypto";
import { mkdir, readFile, rm, writeFile } from "node:fs/promises";
import path from "node:path";

import { renameReplacing } from "../infra/atomic.js";
import { CliError } from "../errors.js";
import { APP_VERSION } from "../version.js";

export interface ReleaseText { readonly en: string; readonly es: string }
export interface ReleaseHighlight {
  readonly title: ReleaseText;
  readonly body: ReleaseText;
  readonly action?: "memory" | "mcp" | "onboarding";
}
export interface ReleaseNotes {
  readonly version: string;
  readonly title: ReleaseText;
  readonly highlights: readonly ReleaseHighlight[];
  readonly sections?: readonly { readonly title: ReleaseText; readonly entries: readonly ReleaseText[] }[];
}

/** Shipped with the build: release notes work offline and never advertise an uninstalled release. */
export const RELEASES: readonly ReleaseNotes[] = [{
  version: "0.2.1",
  title: { en: "Web order for ChatGPT and Antigravity", es: "Orden web para ChatGPT y Antigravity" },
  highlights: [
    {
      title: { en: "Web search and fetch order for ChatGPT and Antigravity", es: "Orden de búsqueda y descarga web para ChatGPT y Antigravity" },
      body: {
        en: "Choose which web tools the model should try first with providers.chatgpt and providers.antigravity webSearchOrder and webFetchOrder, as for the other providers. Sign in with ChatGPT can also switch its built-in tools off with disabledNativeTools.",
        es: "Elige qué herramientas web debe probar primero el modelo con webSearchOrder y webFetchOrder de providers.chatgpt y providers.antigravity, como en los demás proveedores. Iniciar sesión con ChatGPT también puede apagar sus herramientas integradas con disabledNativeTools.",
      },
    },
  ],
  sections: [
    {
      title: { en: "Added", es: "Novedades" },
      entries: [
        {
          en: "webSearchOrder and webFetchOrder for Sign in with ChatGPT and Antigravity. Antigravity has a native search but no native fetch, so its fetch order offers Moxen's web_fetch and Exa.",
          es: "webSearchOrder y webFetchOrder para Iniciar sesión con ChatGPT y Antigravity. Antigravity tiene búsqueda nativa pero no descarga nativa, así que su orden de descarga ofrece web_fetch de Moxen y Exa.",
        },
        {
          en: "disabledNativeTools for Sign in with ChatGPT removes the listed built-in tools from the model's list when a session starts.",
          es: "disabledNativeTools para Iniciar sesión con ChatGPT quita de la lista del modelo las herramientas integradas indicadas al empezar una sesión.",
        },
      ],
    },
    {
      title: { en: "Improved", es: "Mejoras" },
      entries: [
        {
          en: "In Settings, the Moxen update card stays above the scrolling list, and the content leaves a column free for the scrollbar.",
          es: "En Ajustes, la tarjeta de actualización de Moxen se queda sobre la lista con desplazamiento, y el contenido deja libre una columna para la barra de desplazamiento.",
        },
        {
          en: "Release builds now have 45 minutes instead of 30, so a slow Windows runner is not cancelled.",
          es: "Las compilaciones de versión tienen ahora 45 minutos en lugar de 30, para que un ejecutor lento de Windows no se cancele.",
        },
      ],
    },
  ],
}, {
  version: "0.2.0",
  title: { en: "SQLite store, new providers and multi-account sign-in", es: "Almacén SQLite, nuevos proveedores e inicio de sesión con varias cuentas" },
  highlights: [
    {
      title: { en: "Transactional SQLite thread store", es: "Almacén de hilos en SQLite" },
      body: {
        en: "Threads, turns, messages and delegations now live in store.db instead of JSONL ledgers. Existing stores import automatically on first start, and moxen store path|info|sql|dump|check|backup|prune-legacy let you inspect and back up the database safely.",
        es: "Los hilos, turnos, mensajes y delegaciones ahora viven en store.db en lugar de archivos JSONL. Los almacenes existentes se importan solos al arrancar, y moxen store path|info|sql|dump|check|backup|prune-legacy te dejan inspeccionar y respaldar la base sin parar el servidor.",
      },
    },
    {
      title: { en: "Desktop app, in development", es: "App de escritorio, en desarrollo" },
      body: {
        en: "A native Rust/GPUI desktop app is being built in the repository: live transcripts, model and effort pickers, inline permissions and questions, Git and Diff tabs, Cmd+K search, research runs and in-place Settings. It is not part of this download yet; the terminal app and the CLI are what this release ships.",
        es: "Se está construyendo una app de escritorio nativa en Rust/GPUI en el repositorio: transcripciones en vivo, selector de modelo y esfuerzo, permisos y preguntas en línea, pestañas de Git y Diff, búsqueda con Cmd+K, investigaciones y Ajustes en el sitio. Todavía no forma parte de esta descarga; esta versión incluye la app de terminal y la CLI.",
      },
    },
    {
      title: { en: "Antigravity, Mistral Vibe and ACP v1", es: "Antigravity, Mistral Vibe y ACP v1" },
      body: {
        en: "Run Antigravity (agy), opt-in Mistral Vibe (providers.vibe.enabled) and any ACP v1 agent with registry discovery, quota tracking and a lazy per-session MCP gateway. Onboarding now detects installed CLIs inline.",
        es: "Usa Antigravity (agy), Mistral Vibe opcional (providers.vibe.enabled) y cualquier agente ACP v1 con registro de agentes, seguimiento de cuotas y una pasarela MCP perezosa por sesión. La guía inicial ahora detecta las CLI instaladas sin salir.",
      },
      action: "onboarding",
    },
    {
      title: { en: "Multiple accounts and Sign in with ChatGPT", es: "Varias cuentas e inicio con ChatGPT" },
      body: {
        en: "Manage provider accounts and update all CLIs from the new Providers overview in Settings or moxen providers accounts. Sign in with ChatGPT OAuth 2.0 over the WebSocket Responses transport with verified Codex companion pairing.",
        es: "Gestiona cuentas de proveedor y actualiza todas las CLI desde el resumen de Proveedores en Ajustes o moxen providers accounts. Inicia sesión con ChatGPT por OAuth 2.0 sobre WebSocket Responses y vincula el acompañante de Codex.",
      },
    },
    {
      title: { en: "Memory manager, thread cost and context warnings", es: "Gestor de memoria, coste por hilo y avisos de contexto" },
      body: {
        en: "Browse, search and edit memories right inside Settings → Memory. The Context tab now shows API-equivalent cost by model, and threads warn the running model when context passes Hand off at or shared usage runs low.",
        es: "Consulta, busca y edita recuerdos directo en Ajustes → Memoria. La pestaña Contexto muestra ahora el coste equivalente de API por modelo, y los hilos avisan al modelo en marcha cuando el contexto pasa de Pasar a otro hilo en o se agota el uso.",
      },
      action: "memory",
    },
  ],
  sections: [
    {
      title: { en: "Added", es: "Novedades" },
      entries: [
        {
          en: "SQLite thread store (store.db, format 2) with inline import of existing JSONL ledgers on first start and read-only moxen store path|info|sql|dump|check|backup|prune-legacy commands.",
          es: "Almacén de hilos en SQLite (store.db, formato 2) con importación automática de los archivos JSONL al arrancar y los comandos de solo lectura moxen store path|info|sql|dump|check|backup|prune-legacy.",
        },
        {
          en: "In development, not in this download: a standalone Rust/GPUI desktop app (src/desktop) with live transcripts, model picker, inline permissions and questions, Git and Diff inspector tabs, work view, Cmd+K thread search, research runs and in-place Settings.",
          es: "En desarrollo, no incluida en esta descarga: una app de escritorio independiente en Rust/GPUI (src/desktop) con transcripciones en vivo, selector de modelos, permisos y preguntas en línea, inspector de Git y Diff, vista de trabajo, búsqueda Cmd+K, investigaciones y Ajustes en el sitio.",
        },
        {
          en: "Generic stdio JSON-RPC ACP v1 provider driver with registry discovery, background task tracking and stop/output, ask_question, steering, compaction, resume/fork and a lazy per-session MCP gateway.",
          es: "Controlador genérico ACP v1 por stdio JSON-RPC con descubrimiento en el registro, seguimiento, salida y parada de tareas en segundo plano, ask_question, desvío de turnos, compactación, reanudación/bifurcación y pasarela MCP perezosa por sesión.",
        },
        {
          en: "Dedicated Antigravity (agy) provider with Gemini 4 backdrops (argon, carbon, hydrogen, neon), quota and credit tracking, and interactive OAuth code paste.",
          es: "Proveedor propio para Antigravity (agy) con fondos de Gemini 4 (argon, carbon, hydrogen y neon), seguimiento de cuotas y créditos y pegado interactivo de código OAuth.",
        },
        {
          en: "Opt-in Mistral Vibe provider (providers.vibe.enabled) over vibe-app-server with model discovery, permissions, steering, compaction, plan usage and moxen update vibe.",
          es: "Proveedor opcional de Mistral Vibe (providers.vibe.enabled) sobre vibe-app-server con descubrimiento de modelos, permisos, desvío de turnos, compactación, uso del plan y moxen update vibe.",
        },
        {
          en: "Account-addressed routing, a Providers overview page in TUI and desktop Settings, moxen providers accounts, an update-all CLI action and opt-in independent provider profiles.",
          es: "Enrutamiento por cuenta, una página de resumen de Proveedores en los Ajustes de la TUI y el escritorio, moxen providers accounts, actualización conjunta de todas las CLI y perfiles independientes por proveedor.",
        },
        {
          en: "Sign in with ChatGPT OAuth 2.0 login (moxen providers chatgpt and pair-codex) with OS keychain token storage, WebSocket Responses transport and verified Codex companion pairing.",
          es: "Inicio de sesión con ChatGPT por OAuth 2.0 (moxen providers chatgpt y pair-codex) con tokens en el llavero del sistema, transporte WebSocket Responses y vinculación verificada del acompañante de Codex.",
        },
        {
          en: "Manual Continue in a new thread moves pending Work queue entries to the new thread, preserving schedules, conditions, holds, order and attachments.",
          es: "Continuar manualmente en un hilo nuevo traslada las entradas pendientes de la Cola de trabajo al hilo nuevo conservando horarios, condiciones, retenciones, orden y adjuntos.",
        },
        {
          en: "Per-thread API-equivalent cost by model in the TUI and desktop Context tabs (context_usage), plus runtime context warnings when a thread crosses the Hand off at line.",
          es: "Coste equivalente de API por hilo y por modelo en la pestaña Contexto de la TUI y el escritorio (context_usage), además de avisos al modelo cuando el hilo supera Pasar a otro hilo en.",
        },
        {
          en: "Usage protection notify now informs the running model (with notify-user keeping user-only alerts), and server stop/restart drains running turns first (restartDrainTimeout, 2 minutes by default).",
          es: "La Protección de uso en modo notify ahora avisa al modelo en marcha (notify-user conserva el aviso solo para ti), y al parar o reiniciar el servidor los turnos en curso se drenan primero (restartDrainTimeout, 2 minutos por defecto).",
        },
        {
          en: "New agent tools: task_unsettle, task_snooze, message_queue_list/edit/remove, read-only settings_read, project_list/project_resolve/project_register, plus queue and repository options on delegate.",
          es: "Nuevas herramientas para agentes: task_unsettle, task_snooze, message_queue_list/edit/remove, settings_read de solo lectura, project_list/project_resolve/project_register y las opciones queue y repository en delegate.",
        },
        {
          en: "Sessions start with global and project main memories plus a bounded index wrapped as untrusted context; timeline cards mark turns that ran with updated runtime instructions.",
          es: "Las sesiones arrancan con las memorias main global y del proyecto y un índice acotado envuelto como contexto no fiable; la línea temporal marca los turnos que han recibido instrucciones actualizadas.",
        },
      ],
    },
    {
      title: { en: "Improved", es: "Mejoras" },
      entries: [
        {
          en: "Settings → Memory now embeds the full memory manager directly (search, open, edit and delete) instead of hiding it behind a modal button.",
          es: "Ajustes → Memoria integra ahora el gestor completo de memorias (buscar, abrir, editar y borrar) en lugar de esconderlo tras un botón modal.",
        },
        {
          en: "A per-model price editor in TUI and desktop Settings replaces raw model=USD inputs, alongside shipped pricing for OpenCode Go/Zen, GPT-6.2 and Claude 5.2/5.5 models.",
          es: "Un editor de precios por modelo en los Ajustes de la TUI y el escritorio sustituye la entrada manual model=USD, con tarifas incluidas para OpenCode Go/Zen, GPT-6.2 y Claude 5.2/5.5.",
        },
        {
          en: "Harness profiles gain reasoning-effort checklists with custom levels, nested model lists and models.dev metadata enrichment on /v1/models discovery.",
          es: "Los perfiles de Harness ganan listas de niveles de esfuerzo (incluidos niveles propios), listas de modelos anidadas y metadatos de models.dev al descubrir /v1/models.",
        },
        {
          en: "Onboarding guides provider setup and detects installed CLIs inline, and the TUI replaces per-modal key handlers with a centralized LIFO keyboard layer router.",
          es: "La guía inicial acompaña la configuración de proveedores y detecta las CLI instaladas en línea, y la TUI unifica los atajos en un enrutador de capas LIFO para que los cuadros de texto no pierdan teclas.",
        },
        {
          en: "Work-queue admission and usage protection now check the selected model pool's quota windows instead of the whole provider.",
          es: "La admisión de la Cola de trabajo y la Protección de uso comprueban ahora las ventanas de cuota del grupo del modelo elegido en vez de todo el proveedor.",
        },
        {
          en: "Runtime notices reach Codex as turn-scoped developer items so user prompts stay verbatim; Vibe /btw copies the live session or falls back to a bounded thread digest.",
          es: "Los avisos internos llegan a Codex como elementos de rol developer acotados al turno para no tocar tu prompt; en Vibe, /btw copia la sesión en curso o usa un resumen acotado del hilo.",
        },
        {
          en: "Mistral Vibe routes MCP servers with per-tool exclusions through a shared lazy loopback gateway instead of withholding the entire server.",
          es: "Mistral Vibe enruta los servidores MCP con exclusiones por herramienta mediante una pasarela loopback perezosa en lugar de retirar el servidor entero.",
        },
        {
          en: "Compact usage gauges group Plan usage by subcategory and omit Antigravity's third-party Claude and GPT pools; the Agents tab hides empty subagent sections.",
          es: "Los indicadores compactos agrupan el uso del plan por subcategoría y omiten las cuotas de terceros de Claude y GPT en Antigravity; la pestaña Agentes oculta la sección de subagentes cuando está vacía.",
        },
      ],
    },
    {
      title: { en: "Changed", es: "Cambios" },
      entries: [
        {
          en: "Standalone Codex is retired to companion-only use paired with a verified Sign in with ChatGPT account, and the standalone Codex sidebar tab is removed.",
          es: "Codex independiente pasa a funcionar solo como acompañante vinculado a una cuenta verificada de ChatGPT, y desaparece su pestaña propia en la barra lateral.",
        },
        {
          en: "Native subagent tools are disabled in Claude (Agent and Task), OpenCode and Mistral Vibe (VIBE_ENABLE_SUBAGENTS=false, agents.*) so delegation stays tracked in Moxen.",
          es: "Se desactivan los subagentes nativos en Claude (Agent y Task), OpenCode y Mistral Vibe (VIBE_ENABLE_SUBAGENTS=false, agents.*) para que toda delegación quede registrada en Moxen.",
        },
        {
          en: "Usage stats roll all accounts of a provider into one bucket and merge identical model IDs across providers.",
          es: "Las estadísticas de uso agrupan todas las cuentas de un mismo proveedor y unen los modelos con el mismo ID entre proveedores.",
        },
        {
          en: "Config files and the thread store carry formatVersion checks; do not run 0.1.5 or earlier against a migrated format-2 store (0.2.0 refuses self-update rollback to 0.1.5).",
          es: "La configuración y el almacén llevan control de formatVersion; no ejecutes 0.1.5 ni versiones anteriores sobre un almacén migrado a formato 2 (0.2.0 rechaza volver atrás a 0.1.5 con self-update).",
        },
      ],
    },
    {
      title: { en: "Fixed", es: "Correcciones" },
      entries: [
        {
          en: "GFM tables nested inside list items, task list items and blockquotes render as tables in the TUI instead of literal pipe characters.",
          es: "Las tablas GFM anidadas dentro de listas, listas de tareas y citas se dibujan ahora como tablas en la TUI en lugar de barras verticales literales.",
        },
        {
          en: "Claude threads keep their saved history across server restarts by running SDK calls under each account's config folder, and /btw handles thinking-only and multi-block replies cleanly.",
          es: "Los hilos de Claude conservan su historial tras reiniciar el servidor al ejecutar el SDK con la carpeta de cada cuenta, y /btw resuelve bien respuestas de solo pensamiento o de varios bloques.",
        },
        {
          en: "Manual Continue refuses while a turn is running (THREAD_BUSY), caps multi-hop handoff documents so long chains never overflow, and keeps canonical turn numbering across reverts and exports.",
          es: "Continuar manualmente se rechaza si hay un turno en marcha (THREAD_BUSY), los traspasos largos quedan acotados para no desbordar y la numeración de turnos se mantiene coherente al revertir o exportar.",
        },
        {
          en: "Bare /compact turns are marked as maintenance and skipped by task reporting so delegated settles reach their parent once; OpenCode /compact finishes cleanly on session.idle.",
          es: "Los turnos /compact a secas se marcan como mantenimiento y no ensucian el informe al hilo padre; en OpenCode, /compact termina bien al recibir session.idle.",
        },
        {
          en: "OpenCode providers with failing or slow auth probes stay visible with authStatus instead of disappearing, and wedged sessions recover while keeping permission rules.",
          es: "Los proveedores de OpenCode cuya comprobación de sesión falla o tarda siguen visibles con authStatus en lugar de desaparecer, y las sesiones bloqueadas se recuperan manteniendo los permisos.",
        },
        {
          en: "Usage windows a provider stops reporting clear from limits and forecasts, and Antigravity quota-exhaustion replies raise a rate-limit notice and trigger a usage refresh.",
          es: "Las ventanas de uso que un proveedor deja de informar desaparecen de los límites y previsiones, y los avisos de cuota agotada en Antigravity muestran el límite y refrescan el uso.",
        },
        {
          en: "Reopening a removed project folder revives its original id, threads and settings, and web_fetch opens a fresh connection per hop to avoid idle ECONNRESET errors.",
          es: "Volver a abrir la carpeta de un proyecto eliminado recupera su id, sus hilos y sus ajustes, y web_fetch abre una conexión nueva en cada salto para evitar cortes ECONNRESET por inactividad.",
        },
        {
          en: "For the complete commit-by-commit list of all 460 changes since 0.1.5, see the v0.2.0 release notes on GitHub.",
          es: "Para ver la lista completa commit a commit de los 460 cambios desde 0.1.5, consulta las notas de la versión v0.2.0 en GitHub.",
        },
      ],
    },
  ],
}, {
  version: "0.1.2",
  title: { en: "Make yourself at home", es: "Ponte a gusto" },
  sections: [
    {
      title: { en: "Added", es: "Novedades" },
      entries: [
        { en: "A full-page getting-started guide with appearance controls, inline model selection, memory choices, MCP setup and project selection.", es: "Una guía a pantalla completa con ajustes de aspecto, selección de modelos, opciones de memoria, conexiones MCP y selección de proyecto." },
        { en: "Local semantic memory setup directly in onboarding: download, check retrieval and speed, and index existing memories before activation. A dedicated Memory settings page includes model loading and per-provider participation switches.", es: "Configura la memoria por significado desde la guía: descarga el modelo, comprueba aciertos y velocidad e indexa los recuerdos antes de activarla. La página Memoria reúne sus ajustes; cada proveedor conserva su interruptor." },
        { en: "Offline release history with feature highlights, detailed change lists, and a separate read acknowledgement for each version.", es: "Historial de versiones sin conexión, con funciones destacadas, listas detalladas de cambios y confirmación de lectura por versión." },
      ],
    },
    {
      title: { en: "Improved", es: "Mejoras" },
      entries: [
        { en: "Appearance choices are visible, and memory is a plain three-way choice rather than a settings slider. Onboarding has its own animated thread field and respects Static and Off.", es: "Las opciones de aspecto están a la vista y la memoria es una elección directa entre tres opciones en vez del selector de Ajustes. La guía tiene su propio fondo animado y respeta Estático y Desactivado." },
        { en: "The CLI and release viewer report the same package version.", es: "La CLI y el historial de novedades muestran la misma versión del paquete." },
      ],
    },
  ],
  highlights: [
    {
      title: { en: "A place to start", es: "Por dónde empezar" },
      body: { en: "Walk through appearance, models, memory and tools. Keep your existing setup, change what you need, and return to the guide whenever you like.", es: "Repasa el aspecto, los modelos, la memoria y las herramientas. Conserva tus ajustes, cambia lo que necesites y vuelve a la guía cuando quieras." },
      action: "onboarding",
    },
    {
      title: { en: "Memory, your way", es: "La memoria, a tu manera" },
      body: { en: "Choose memory with embeddings to download and validate a local model right in the guide. Manage setup, keyword fallback and model loading on the Memory settings page.", es: "Elige la memoria con embeddings para descargar y comprobar un modelo local desde la guía. Gestiona la instalación, la búsqueda por palabras clave y la carga del modelo en la página Memoria de Ajustes." },
      action: "memory",
    },
    {
      title: { en: "Bring your tools", es: "Conecta tus herramientas" },
      body: { en: "MCP servers give agents access to tools and services you use. Add one in the guide or Settings, choose which providers get it, and test the connection inline.", es: "Los servidores MCP dan a los agentes acceso a las herramientas y servicios que usas. Añade uno desde la guía o Ajustes, elige qué proveedores lo reciben y prueba la conexión sin salir." },
      action: "mcp",
    },
  ],
}];

export interface ExperienceState {
  readonly onboardingCompleted: boolean;
  readonly seenReleases: readonly string[];
}
export interface ExperienceSnapshot extends ExperienceState {
  readonly version: string;
  readonly releases: readonly ReleaseNotes[];
}

export async function readExperience(storeRoot: string): Promise<ExperienceSnapshot> {
  let state: ExperienceState = { onboardingCompleted: false, seenReleases: [] };
  try {
    const raw: unknown = JSON.parse(await readFile(path.join(storeRoot, "experience.json"), "utf8"));
    if (raw !== null && typeof raw === "object" && !Array.isArray(raw)) {
      const value = raw as Record<string, unknown>;
      state = {
        onboardingCompleted: value.onboardingCompleted === true,
        seenReleases: Array.isArray(value.seenReleases) ? value.seenReleases.filter((v): v is string => typeof v === "string") : [],
      };
    }
  } catch (cause) {
    if (!(cause instanceof SyntaxError) && (cause as NodeJS.ErrnoException).code !== "ENOENT") throw cause;
  }
  return { ...state, version: APP_VERSION, releases: RELEASES };
}

// Two windows may acknowledge different releases at once. Merge inside one queue per store.
const writes = new Map<string, Promise<unknown>>();
export async function updateExperience(storeRoot: string, update: { readonly completeOnboarding?: boolean; readonly seenRelease?: string }): Promise<ExperienceSnapshot> {
  if (update.seenRelease !== undefined && !RELEASES.some((release) => release.version === update.seenRelease)) {
    throw new CliError("INVALID_RELEASE", "That release is not included in this Moxen build.");
  }
  const key = path.resolve(storeRoot);
  const next = (writes.get(key) ?? Promise.resolve()).catch(() => undefined).then(async () => {
    const current = await readExperience(storeRoot);
    const state: ExperienceState = {
      onboardingCompleted: current.onboardingCompleted || update.completeOnboarding === true,
      seenReleases: [...new Set([...current.seenReleases, ...(update.seenRelease ? [update.seenRelease] : [])])],
    };
    await mkdir(storeRoot, { recursive: true });
    const file = path.join(storeRoot, "experience.json");
    const tmp = `${file}.${randomUUID()}.tmp`;
    try {
      await writeFile(tmp, `${JSON.stringify(state, null, 2)}\n`, "utf8");
      await renameReplacing(tmp, file);
    } finally {
      await rm(tmp, { force: true });
    }
    return { ...current, ...state };
  });
  writes.set(key, next);
  try { return await next; }
  finally { if (writes.get(key) === next) writes.delete(key); }
}
