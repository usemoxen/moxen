//! The research run's mock data: the orchestrator's plan for a run, and the
//! children it runs — researchers, critics and the finalizer — at three sizes
//! and four moments (`plan`, `running`, `reviewing`, `finished`).
//!
//! Nothing here talks to a server. The shapes follow what the run will carry
//! once it does (`LOCAL-075`): an area of the question per researcher with a
//! model of its own, critics with a lens and a model, one finalizer, and a
//! budget in threads and tokens.

use crate::language::desktop;

/// What a child of a run is doing.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ChildState {
    /// It has not started: the run waits for a critic, or for its turn.
    Waiting,
    Working,
    Done,
    Failed,
}

impl ChildState {
    pub fn label(self) -> &'static str {
        match self {
            Self::Waiting => desktop("waiting", "en espera"),
            Self::Working => desktop("working", "trabajando"),
            Self::Done => desktop("done", "listo"),
            Self::Failed => desktop("failed", "falló"),
        }
    }
}

/// Which part of a run a child plays.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Role {
    Researcher,
    Critic,
    Finalizer,
}

impl Role {
    pub fn label(self) -> &'static str {
        match self {
            Self::Researcher => desktop("Researcher", "Investigador"),
            Self::Critic => desktop("Critic", "Crítico"),
            Self::Finalizer => desktop("Finalizer", "Redactor"),
        }
    }
}

/// Who said a line in a child's transcript.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Who {
    /// The orchestrator's brief for this child.
    Lead,
    /// The child's own words.
    Child,
    /// A tool it ran.
    Tool,
}

/// One line of a child's transcript.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Line {
    pub who: Who,
    pub text: String,
}

impl Line {
    fn lead(text: impl Into<String>) -> Self {
        Self {
            who: Who::Lead,
            text: text.into(),
        }
    }

    fn child(text: impl Into<String>) -> Self {
        Self {
            who: Who::Child,
            text: text.into(),
        }
    }

    fn tool(text: impl Into<String>) -> Self {
        Self {
            who: Who::Tool,
            text: text.into(),
        }
    }
}

/// One child of a run: the thread that does one piece of the work.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Child {
    /// The pane's key, and the child thread's name in the fixtures.
    pub id: String,
    pub role: Role,
    /// The lens a critic reads through ("Evidence", "Risks", …).
    pub lens: Option<String>,
    /// The area of the question this child covers, as its title.
    pub title: String,
    /// One line of what it covers.
    pub brief: String,
    pub model: String,
    /// The provider driver, for the mark and the colour.
    pub provider: &'static str,
    pub state: ChildState,
    /// What the pane's footer reads: "working · 3m 18s".
    pub note: String,
    pub lines: Vec<Line>,
}

impl Child {
    /// Whether the child's thread is running.
    pub fn working(&self) -> bool {
        self.state == ChildState::Working
    }
}

/// Where a whole run is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Phase {
    Planning,
    Researching,
    Reviewing,
    Finished,
}

impl Phase {
    pub fn label(self) -> &'static str {
        match self {
            Self::Planning => desktop("Planning", "Planificando"),
            Self::Researching => desktop("Researching", "Investigando"),
            Self::Reviewing => desktop("Reviewing", "Revisando"),
            Self::Finished => desktop("Finished", "Terminado"),
        }
    }
}

/// A run: its question, its phase and its children.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Run {
    /// The parent thread's title: the run is one row in the thread list.
    pub parent: String,
    pub question: String,
    pub phase: Phase,
    /// How long it has run, as the titlebar reads it.
    pub elapsed: String,
    /// The budget it was approved with.
    pub threads: usize,
    pub tokens: String,
    pub children: Vec<Child>,
    /// The finalizer's report, once it has written one.
    pub report: Option<String>,
}

impl Run {
    pub fn child(&self, id: &str) -> Option<&Child> {
        self.children.iter().find(|child| child.id == id)
    }

    pub fn panes(&self) -> Vec<String> {
        self.children.iter().map(|child| child.id.clone()).collect()
    }

    /// How many of the run's children are still on their way.
    pub fn working(&self) -> usize {
        self.children
            .iter()
            .filter(|child| child.state == ChildState::Working)
            .count()
    }
}

/// One area of the question the plan proposes to hand a researcher.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Area {
    pub title: String,
    pub covers: String,
    pub model: String,
}

/// A critic the plan proposes, with the lens it reads through.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Critic {
    pub lens: String,
    pub covers: String,
    pub model: String,
}

/// The orchestrator's plan, as the card in the thread shows it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Plan {
    pub question: String,
    pub areas: Vec<Area>,
    pub critics: Vec<Critic>,
    pub finalizer: String,
    pub finalizer_covers: String,
    pub threads: usize,
    pub tokens: String,
    /// What the orchestrator said the last time the person asked for changes.
    pub note: Option<String>,
    /// How many times it has answered.
    pub revisions: usize,
}

impl Plan {
    /// The question split into `count` children: researchers first, then the
    /// three critics a run of this size carries, then the finalizer.
    pub fn for_children(&self, count: usize) -> Self {
        let mut plan = self.clone();
        // Three children is one of each; five adds two areas; nine is the
        // full run, with all three critics' lenses.
        let critics = if count <= 5 { 1 } else { 3 };
        plan.critics.truncate(critics);
        plan.areas
            .truncate(count.saturating_sub(critics + 1).max(1));
        plan.threads = plan.areas.len() + plan.critics.len() + 2;
        plan.tokens = match plan.areas.len() {
            0..=1 => "≈ 380k tokens".to_string(),
            2..=3 => "≈ 940k tokens".to_string(),
            _ => "≈ 1.9M tokens".to_string(),
        };
        plan
    }

    /// The orchestrator's answer to "ask for changes": it revises one line,
    /// as the concept has it, and says what it changed.
    pub fn revised(&self) -> Self {
        let mut plan = self.clone();
        plan.revisions += 1;
        if let Some(second) = plan.areas.get_mut(1) {
            second.covers = desktop(
                "Replays and idempotency keys, and how each client treats a retry.",
                "Repeticiones y claves de idempotencia, y cómo trata cada cliente un reintento.",
            )
            .to_string();
        } else if let Some(first) = plan.areas.first_mut() {
            first.covers = desktop(
                "How each library signs a body, and what it does on a replay.",
                "Cómo firma cada biblioteca un cuerpo, y qué hace ante una repetición.",
            )
            .to_string();
        }
        if let Some(first) = plan.areas.first_mut() {
            first.model = "Haiku 4.5".to_string();
        }
        plan.finalizer = "Sonnet 5.5".to_string();
        plan.note = Some(desktop(
            "Read your note. The second area now covers replays, the first runs on Haiku 4.5, and the finalizer moved to Sonnet 5.5.",
            "Leí tu nota. La segunda área ahora cubre repeticiones, la primera corre en Haiku 4.5 y el redactor pasó a Sonnet 5.5.",
        )
        .to_string());
        plan
    }
}

/// The plan a run of `fixture` starts from.
pub fn plan(fixture: &str) -> Plan {
    let question = desktop(
        "Compare webhook signature libraries and how they treat replays",
        "Compara las bibliotecas de firmas de webhooks y cómo tratan las repeticiones",
    );
    let mut plan = Plan {
        question: question.to_string(),
        areas: vec![
            Area {
                title: desktop("Signing and verification", "Firma y verificación").to_string(),
                covers: desktop(
                    "How each library signs a body and verifies a signature.",
                    "Cómo firma cada biblioteca un cuerpo y verifica una firma.",
                )
                .to_string(),
                model: "Opus 5.5".to_string(),
            },
            Area {
                title: desktop("Replay protection", "Protección contra repeticiones").to_string(),
                covers: desktop(
                    "Timestamps, tolerances and what happens on a replay.",
                    "Marcas de tiempo, tolerancias y qué pasa ante una repetición.",
                )
                .to_string(),
                model: "Opus 5.5".to_string(),
            },
            Area {
                title: desktop("Retries and delivery", "Reintentos y entrega").to_string(),
                covers: desktop(
                    "How each sender retries, and what the receiver must tolerate.",
                    "Cómo reintenta cada emisor y qué debe tolerar el receptor.",
                )
                .to_string(),
                model: "GPT-6.1".to_string(),
            },
            Area {
                title: desktop("Key rotation", "Rotación de claves").to_string(),
                covers: desktop(
                    "Rolling a secret without dropping deliveries.",
                    "Rotar un secreto sin perder entregas.",
                )
                .to_string(),
                model: "Sonnet 5.5".to_string(),
            },
            Area {
                title: desktop("Operational limits", "Límites operativos").to_string(),
                covers: desktop(
                    "Body sizes, timeouts and what each library refuses.",
                    "Tamaños de cuerpo, tiempos de espera y qué rechaza cada biblioteca.",
                )
                .to_string(),
                model: "Haiku 4.5".to_string(),
            },
        ],
        critics: vec![
            Critic {
                lens: desktop("Evidence", "Evidencia").to_string(),
                covers: desktop(
                    "Are the claims backed by the code or by a doc?",
                    "¿Las afirmaciones se apoyan en el código o en una guía?",
                )
                .to_string(),
                model: "Opus 5.5".to_string(),
            },
            Critic {
                lens: desktop("Risks", "Riesgos").to_string(),
                covers: desktop(
                    "What breaks in production if this is right?",
                    "¿Qué se rompe en producción si esto es correcto?",
                )
                .to_string(),
                model: "Opus 5.5".to_string(),
            },
            Critic {
                lens: desktop("Alternatives", "Alternativas").to_string(),
                covers: desktop(
                    "What would a different library have done better?",
                    "¿Qué habría hecho mejor otra biblioteca?",
                )
                .to_string(),
                model: "GPT-6.1".to_string(),
            },
        ],
        finalizer: "Opus 5.5".to_string(),
        finalizer_covers: desktop(
            "Writes the answer from the validated reports only.",
            "Escribe la respuesta solo con los informes validados.",
        )
        .to_string(),
        threads: 10,
        tokens: "≈ 1.9M tokens".to_string(),
        note: None,
        revisions: 0,
    };
    if fixture == "plan-revised" {
        plan = plan.revised();
    }
    plan
}

/// The run `fixture` shows, with `children` children in it (3, 5 and 9 are the
/// sizes the stills use). `--fixture plan` has a card waiting and nothing
/// running; the rest are a run in progress or done.
pub fn run(fixture: &str, children: usize) -> Run {
    let children = children.clamp(1, 9);
    let plan = plan(fixture).for_children(children);
    let phase = match fixture {
        "reviewing" => Phase::Reviewing,
        "finished" => Phase::Finished,
        "plan" => Phase::Planning,
        _ => Phase::Researching,
    };
    let mut built = Vec::new();
    let critics = plan.critics.len();
    let researchers = children.saturating_sub(critics + 1).max(1);
    for at in 0..researchers {
        let area = plan.areas.get(at).cloned().unwrap_or_else(|| Area {
            title: desktop("Further reading", "Lecturas adicionales").to_string(),
            covers: desktop(
                "Whatever the critics' gaps name next.",
                "Lo que nombren los huecos de los críticos.",
            )
            .to_string(),
            model: "Opus 5.5".to_string(),
        });
        let (state, note) = match phase {
            Phase::Planning => (
                ChildState::Waiting,
                desktop("waiting for approval", "esperando aprobación"),
            ),
            // Three researchers working, and the rest of the run waiting.
            Phase::Researching if at < 3 => (ChildState::Working, working(at)),
            Phase::Researching => (ChildState::Waiting, desktop("queued", "en cola")),
            Phase::Reviewing | Phase::Finished => (ChildState::Done, done(at)),
        };
        built.push(Child {
            id: format!("researcher-{}", at + 1),
            role: Role::Researcher,
            lens: None,
            title: area.title,
            brief: area.covers,
            model: area.model,
            provider: if at == 0 { "codex" } else { "claudeAgent" },
            state,
            note: note.to_string(),
            lines: researcher_lines(at, state),
        });
        if phase == Phase::Finished && at == 0 {
            // The finished run's reports are in: the finalizer reads them.
        }
    }
    for (at, critic) in plan.critics.iter().enumerate() {
        let (state, note) = match phase {
            Phase::Planning => (
                ChildState::Waiting,
                desktop("waiting for approval", "esperando aprobación"),
            ),
            Phase::Researching if at == 0 => (
                ChildState::Waiting,
                desktop(
                    "waiting for the researchers",
                    "esperando a los investigadores",
                ),
            ),
            Phase::Researching => (ChildState::Waiting, desktop("queued", "en cola")),
            Phase::Reviewing if at == 0 => (
                ChildState::Working,
                desktop("reading for gaps · 1m 20s", "buscando huecos · 1m 20s"),
            ),
            Phase::Reviewing => (
                ChildState::Waiting,
                desktop("waiting its turn", "esperando su turno"),
            ),
            Phase::Finished => (ChildState::Done, desktop("done · 2m 05s", "listo · 2m 05s")),
        };
        built.push(Child {
            id: format!("critic-{}", at + 1),
            role: Role::Critic,
            lens: Some(critic.lens.clone()),
            title: critic.lens.clone(),
            brief: critic.covers.clone(),
            model: critic.model.clone(),
            provider: if at == 2 { "codex" } else { "claudeAgent" },
            state,
            note: note.to_string(),
            lines: critic_lines(&critic.lens, state),
        });
    }
    let (state, note) = match phase {
        Phase::Planning => (
            ChildState::Waiting,
            desktop("waiting for approval", "esperando aprobación"),
        ),
        Phase::Researching => (
            ChildState::Waiting,
            desktop("waiting for the critics", "esperando a los críticos"),
        ),
        Phase::Reviewing => (
            ChildState::Waiting,
            desktop("waiting for a critic verdict", "esperando el veredicto"),
        ),
        Phase::Finished => (ChildState::Done, desktop("done · 4m 12s", "listo · 4m 12s")),
    };
    built.push(Child {
        id: "finalizer".to_string(),
        role: Role::Finalizer,
        lens: None,
        title: desktop("The answer", "La respuesta").to_string(),
        brief: plan.finalizer_covers.clone(),
        model: plan.finalizer.clone(),
        provider: "claudeAgent",
        state,
        note: note.to_string(),
        lines: finalizer_lines(phase),
    });
    let report = (phase == Phase::Finished).then(report);
    Run {
        parent: desktop(
            "Webhook signature libraries, compared",
            "Bibliotecas de firmas de webhooks, comparadas",
        )
        .to_string(),
        question: plan.question.clone(),
        phase,
        elapsed: match phase {
            Phase::Planning => "just now".to_string(),
            Phase::Researching => "4m 12s".to_string(),
            Phase::Reviewing => "7m 40s".to_string(),
            Phase::Finished => "11m 05s".to_string(),
        },
        threads: plan.threads,
        tokens: plan.tokens.clone(),
        children: built,
        report,
    }
}

fn working(at: usize) -> &'static str {
    match at {
        0 => desktop("working · 3m 42s", "trabajando · 3m 42s"),
        1 => desktop("working · 3m 18s", "trabajando · 3m 18s"),
        _ => desktop("working · 2m 51s", "trabajando · 2m 51s"),
    }
}

fn done(at: usize) -> &'static str {
    match at {
        0 => desktop("done · 3m 04s", "listo · 3m 04s"),
        1 => desktop("done · 2m 40s", "listo · 2m 40s"),
        _ => desktop("done · 2m 12s", "listo · 2m 12s"),
    }
}

fn researcher_lines(at: usize, state: ChildState) -> Vec<Line> {
    let mut lines = vec![Line::lead(match at {
        0 => desktop(
            "Compare how the leading libraries sign a body, and what they refuse.",
            "Compara cómo firman un cuerpo las bibliotecas principales y qué rechazan.",
        ),
        1 => desktop(
            "Find how each one protects against a replayed request.",
            "Encuentra cómo se protege cada una ante una petición repetida.",
        ),
        _ => desktop(
            "Read the senders' retry rules and what a receiver must tolerate.",
            "Lee las reglas de reintento de los emisores y qué debe tolerar el receptor.",
        ),
    })];
    if state == ChildState::Waiting {
        return lines;
    }
    lines.push(Line::tool(match at {
        0 => "rg \"hmac|signature\" --type ts",
        1 => "rg \"timestamp|tolerance\" --type ts",
        _ => "rg \"retry|backoff\" src/",
    }));
    lines.push(Line::child(match at {
        0 => desktop(
            "Signature checks: all four compare with a constant-time compare; two also check the timestamp. Sources: vendor docs, the code, one test.",
            "Firmas: las cuatro comparan en tiempo constante; dos también revisan la marca de tiempo. Fuentes: documentación, el código y una prueba.",
        ),
        1 => desktop(
            "Replay: only two reject a timestamp outside a window; the rest leave it to the caller. Searching for a test that covers it.",
            "Repeticiones: solo dos rechazan una marca de tiempo fuera de ventana; el resto lo deja al llamador. Buscando una prueba que lo cubra.",
        ),
        _ => desktop(
            "Retries: the senders retry on 5xx only, with jitter. Nothing here is idempotent by default.",
            "Reintentos: los emisores reintentan solo ante 5xx, con jitter. Nada aquí es idempotente por defecto.",
        ),
    }));
    lines
}

fn critic_lines(lens: &str, state: ChildState) -> Vec<Line> {
    let mut lines = vec![Line::lead(format!(
        "{}: {}",
        desktop(
            "Read the reports, not the lead's opinion:",
            "Lee los informes, no la opinión del lead:"
        ),
        desktop(
            "are the claims backed, what breaks, and what did they miss?",
            "¿están respaldadas las afirmaciones, qué se rompe y qué se les escapó?"
        )
    ))];
    if state == ChildState::Working {
        lines.push(Line::tool(desktop(
            "reading 4 reports · 61 claims",
            "leyendo 4 informes · 61 afirmaciones",
        )));
        lines.push(Line::child(match lens {
            _ if lens == desktop("Risks", "Riesgos") => desktop(
                "Risk: the two libraries that check a timestamp default to 5 minutes, and one accepts a missing header.",
                "Riesgo: las dos bibliotecas que revisan la marca de tiempo usan 5 minutos por defecto, y una acepta la cabecera ausente.",
            ),
            _ => desktop(
                "Checking each claim against the file it names.",
                "Revisando cada afirmación contra el archivo que nombra.",
            ),
        }));
    }
    lines
}

fn finalizer_lines(phase: Phase) -> Vec<Line> {
    if phase != Phase::Finished {
        return vec![Line::lead(desktop(
            "Wait for the critics' gaps, then write the answer from the validated reports.",
            "Espera los huecos de los críticos y luego escribe la respuesta con los informes validados.",
        ))];
    }
    vec![
        Line::lead(desktop(
            "Write the answer: what to use, and why.",
            "Escribe la respuesta: qué usar y por qué.",
        )),
        Line::child(report()),
    ]
}

/// The finalizer's answer: what the panes of a finished run hold.
fn report() -> String {
    desktop(
        "Use the library that rejects a replayed timestamp window by default, and keep the constant-time compare. Two of the four accept a missing signature header, so wrap the call rather than trusting it. Retries belong to the sender: idempotency keys on POST, and a tolerance of five minutes, matched to the sender's retry budget.",
        "Usa la biblioteca que rechaza por defecto una ventana de marca de tiempo repetida y conserva la comparación en tiempo constante. Dos de las cuatro aceptan la cabecera de firma ausente, así que envuelve la llamada en lugar de confiar en ella. Los reintentos son del emisor: claves de idempotencia en POST y una tolerancia de cinco minutos, acorde al presupuesto de reintentos del emisor.",
    )
    .to_string()
}

/// The run's children in the sidebar: the role each plays, for the rows that
/// hang under the parent thread.
pub fn children_for(fixture: &str) -> Vec<Child> {
    run(fixture, 5).children
}
