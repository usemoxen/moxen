use rune::Icon;

macro_rules! outline {
    ($name:ident, $body:literal) => {
        pub static $name: Icon = Icon {
            name: stringify!($name),
            view: 24.0,
            body: concat!(r#"<g fill="none" stroke="currentColor" stroke-width="1.7" stroke-linecap="round" stroke-linejoin="round">"#, $body, "</g>"),
        };
    };
}

outline!(
    EDIT,
    r#"<path d="M12 5H5a2 2 0 0 0-2 2v12a2 2 0 0 0 2 2h12a2 2 0 0 0 2-2v-7M9 15l1-4L19 2l3 3-9 9z"/>"#
);
outline!(
    SEARCH,
    r#"<circle cx="10" cy="10" r="7"/><path d="m15 15 6 6"/>"#
);
outline!(
    SIDEBAR,
    r#"<rect x="3" y="3" width="18" height="18" rx="2"/><path d="M9 3v18"/>"#
);
outline!(DOWN, r#"<path d="m6 9 6 6 6-6"/>"#);
outline!(
    PULL_REQUEST,
    r#"<circle cx="6" cy="6" r="2.5"/><circle cx="6" cy="18" r="2.5"/><circle cx="18" cy="18" r="2.5"/><path d="M6 8.5v7M18 15.5V10a3 3 0 0 0-3-3h-4m2-2.5L10.5 7 13 9.5"/>"#
);
outline!(RIGHT, r#"<path d="m9 6 6 6-6 6"/>"#);
outline!(LEFT, r#"<path d="m15 6-6 6 6 6"/>"#);
outline!(
    LAPTOP,
    r#"<path d="M4 16V6a1 1 0 0 1 1-1h14a1 1 0 0 1 1 1v10l2 3H2zM4 16h16"/>"#
);
outline!(
    SERVER,
    r#"<rect x="3" y="3" width="18" height="7" rx="2"/><rect x="3" y="14" width="18" height="7" rx="2"/><path d="M7 6.5h1M7 17.5h1"/>"#
);
outline!(
    WORKTREE,
    r#"<path d="M10 20H4a2 2 0 0 1-2-2V6a2 2 0 0 1 2-2h4l3 3h8a2 2 0 0 1 2 2v4m-9 6v-5m0 4c0 2 2 2 4 2"/><circle cx="12" cy="12" r="2"/><circle cx="18" cy="20" r="2"/>"#
);
outline!(
    FOLDER,
    r#"<path d="M4 20h16a2 2 0 0 0 2-2V8a2 2 0 0 0-2-2h-7.9a2 2 0 0 1-1.69-.9l-.81-1.2A2 2 0 0 0 7.93 3H4a2 2 0 0 0-2 2v13a2 2 0 0 0 2 2z"/>"#
);
outline!(
    LOCK,
    r#"<rect x="4" y="10" width="16" height="11" rx="2"/><path d="M8 10V7a4 4 0 0 1 8 0v3"/>"#
);
outline!(
    ATTACH,
    r#"<path d="m17 7-8 8a2 2 0 0 0 3 3l8-8a4.5 4.5 0 0 0-6.4-6.4L5 12a6 6 0 0 0 8.5 8.5l8-8"/>"#
);
outline!(SEND, r#"<path d="M12 20V4m-7 7 7-7 7 7"/>"#);
outline!(
    COPY,
    r#"<rect x="8" y="8" width="13" height="13" rx="2"/><path d="M16 4a1 1 0 0 0-1-1H5a2 2 0 0 0-2 2v10a1 1 0 0 0 1 1"/>"#
);
outline!(
    SPARK,
    r#"<path d="m12 2 2.4 7.6L22 12l-7.6 2.4L12 22l-2.4-7.6L2 12l7.6-2.4zM20 2v4m-2-2h4"/>"#
);
outline!(EXTERNAL, r#"<path d="M13 3h8v8m0-8L10 14m11 1v5H4V3h5"/>"#);
outline!(FILTER, r#"<path d="M3 5h18l-7 8.5V19l-4 2v-7.5z"/>"#);
outline!(
    ARCHIVE,
    r#"<path d="M4 9v12h16V9M9 13h6"/><rect x="2" y="3" width="20" height="6" rx="1"/>"#
);
outline!(CHART, r#"<path d="M3 3v18h18M8 17V9m5 8V5m5 12v-6"/>"#);
outline!(
    THEME,
    r#"<circle cx="12" cy="12" r="4"/><path d="M12 2v2m0 16v2M2 12h2m16 0h2M5 5l1 1m12 12 1 1m0-14-1 1M6 18l-1 1"/>"#
);
outline!(CHECK, r#"<path d="m5 12 4 4L19 6"/>"#);
outline!(
    RING,
    r#"<circle cx="12" cy="12" r="8" stroke-width="2.4"/>"#
);
outline!(
    ARC,
    r#"<path d="M20 12a8 8 0 0 1-8 8" stroke-width="2.4"/>"#
);
outline!(
    FAIL,
    r#"<circle cx="12" cy="12" r="9"/><path d="M12 7v6m0 3h.01"/>"#
);
outline!(
    PROVIDER,
    r#"<path d="M12 1v22M1 12h22M4 4l16 16M4 20 20 4M8 2l8 20M2 8l20 8M2 16l20-8M8 22l8-20" stroke-width="1.2"/>"#
);
outline!(
    WEAVE_A,
    r#"<path d="M0 4a4 4 0 0 0 4-4M4 8a4 4 0 0 1 4-4" stroke-width="1.15" transform="scale(3)"/>"#
);
outline!(
    WEAVE_B,
    r#"<path d="M4 0a4 4 0 0 0 4 4M0 4a4 4 0 0 1 4 4" stroke-width="1.15" transform="scale(3)"/>"#
);
outline!(
    MARK,
    r#"<path d="M3 18V10a3 3 0 0 1 6 0v5a3 3 0 0 0 6 0v-5a3 3 0 0 1 3-3h3" stroke-width="1.45"/><rect x="20" y="5.6" width="2.8" height="2.8" fill="currentColor" stroke="none"/>"#
);
outline!(PLUS, r#"<path d="M12 5v14M5 12h14"/>"#);
outline!(MINUS, r#"<path d="M5 12h14"/>"#);
outline!(CLOSE, r#"<path d="m6 6 12 12M18 6 6 18"/>"#);
// Lucide `download`: an update to fetch.
outline!(
    DOWNLOAD,
    r#"<path d="M21 15v4a2 2 0 0 1-2 2H5a2 2 0 0 1-2-2v-4"/><path d="m7 10 5 5 5-5"/><path d="M12 15V3"/>"#
);
outline!(
    ALERT,
    r#"<path d="M10.3 3.9 1.8 18a2 2 0 0 0 1.7 3h17a2 2 0 0 0 1.7-3L13.7 3.9a2 2 0 0 0-3.4 0Z"/><path d="M12 9v4m0 3h.01"/>"#
);
outline!(
    GEAR,
    r#"<path d="M12 15a3 3 0 1 0 0-6 3 3 0 0 0 0 6Z"/><path d="M19.4 15a1.7 1.7 0 0 0 .3 1.9l.1.1a2 2 0 1 1-2.8 2.8l-.1-.1a1.7 1.7 0 0 0-1.9-.3 1.7 1.7 0 0 0-1 1.5V21a2 2 0 1 1-4 0v-.1a1.7 1.7 0 0 0-1-1.6 1.7 1.7 0 0 0-1.9.3l-.1.1a2 2 0 1 1-2.8-2.8l.1-.1a1.7 1.7 0 0 0 .3-1.9 1.7 1.7 0 0 0-1.5-1H3a2 2 0 1 1 0-4h.1a1.7 1.7 0 0 0 1.6-1 1.7 1.7 0 0 0-.3-1.9l-.1-.1a2 2 0 1 1 2.8-2.8l.1.1a1.7 1.7 0 0 0 1.9.3h.1a1.7 1.7 0 0 0 1-1.5V3a2 2 0 1 1 4 0v.1a1.7 1.7 0 0 0 1 1.6 1.7 1.7 0 0 0 1.9-.3l.1-.1a2 2 0 1 1 2.8 2.8l-.1.1a1.7 1.7 0 0 0-.3 1.9v.1a1.7 1.7 0 0 0 1.5 1H21a2 2 0 1 1 0 4h-.1a1.7 1.7 0 0 0-1.5 1Z"/>"#
);
outline!(
    SLIDERS,
    r#"<path d="M4 21v-7M4 10V3M12 21v-9M12 8V3M20 21v-5M20 12V3M1 14h6M9 8h6M17 16h6"/>"#
);
outline!(
    CLOCK,
    r#"<circle cx="12" cy="12" r="9"/><path d="M12 7v5l3 3"/>"#
);
outline!(
    LAYERS,
    r#"<path d="m12 2 9 5-9 5-9-5 9-5Z"/><path d="m3 12 9 5 9-5"/><path d="m3 17 9 5 9-5"/>"#
);
outline!(
    BOT,
    r#"<path d="M12 8V4H8M4 8h16a1 1 0 0 1 1 1v9a1 1 0 0 1-1 1H4a1 1 0 0 1-1-1V9a1 1 0 0 1 1-1Z"/><path d="M2 12v4M22 12v4M8 12h.01M16 12h.01"/>"#
);
outline!(
    BRAIN,
    r#"<path d="M9.5 2A2.5 2.5 0 0 1 12 4.5v15a2.5 2.5 0 0 1-4.96.44 2.5 2.5 0 0 1-2.96-3.08 3 3 0 0 1-.34-5.58 2.5 2.5 0 0 1 1.1-4.23A2.5 2.5 0 0 1 9.5 2Z"/><path d="M14.5 2A2.5 2.5 0 0 0 12 4.5v15a2.5 2.5 0 0 0 4.96.44 2.5 2.5 0 0 0 2.96-3.08 3 3 0 0 0 .34-5.58 2.5 2.5 0 0 0-1.1-4.23A2.5 2.5 0 0 0 14.5 2Z"/>"#
);
outline!(
    GITBRANCH,
    r#"<path d="M6 3v12M6 21a3 3 0 1 0 0-6 3 3 0 0 0 0 6ZM18 9a3 3 0 1 0 0-6 3 3 0 0 0 0 6Zm0 0c0 4-4 4-8 4"/>"#
);
outline!(
    PUZZLE,
    r#"<path d="M10 3h4v2.5a2.5 2.5 0 1 0 5 0V3h2v8h-2.5a2.5 2.5 0 1 0 0 5H21v5h-8v-2.5a2.5 2.5 0 1 0-5 0V21H3v-8h2.5a2.5 2.5 0 1 0 0-5H3V3h7Z"/>"#
);
outline!(
    EYE,
    r#"<path d="M2 12s3.5-7 10-7 10 7 10 7-3.5 7-10 7-10-7-10-7Z"/><circle cx="12" cy="12" r="3"/>"#
);
outline!(
    EYE_OFF,
    r#"<path d="M10.7 5.1A10.9 10.9 0 0 1 12 5c6.5 0 10 7 10 7a17 17 0 0 1-2.1 2.9M6.6 6.6A16.7 16.7 0 0 0 2 12s3.5 7 10 7c1.4 0 2.7-.3 3.8-.8M9.9 9.9a3 3 0 0 0 4.2 4.2"/><path d="m2 2 20 20"/>"#
);
outline!(
    REFRESH,
    r#"<path d="M3 12a9 9 0 0 1 15.3-6.4L21 8M21 3v5h-5M21 12a9 9 0 0 1-15.3 6.4L3 16M3 21v-5h5"/>"#
);
outline!(
    TRASH,
    r#"<path d="M3 6h18M8 6V4a1 1 0 0 1 1-1h6a1 1 0 0 1 1 1v2M19 6l-1 14a1 1 0 0 1-1 1H7a1 1 0 0 1-1-1L5 6"/>"#
);
outline!(
    GLOBE,
    r#"<circle cx="12" cy="12" r="9"/><path d="M3 12h18M12 3a14 14 0 0 1 0 18 14 14 0 0 1 0-18Z"/>"#
);
outline!(TERMINAL, r#"<path d="m4 17 6-5-6-5M12 19h8"/>"#);
outline!(
    MOON,
    r#"<path d="M21 12.8A9 9 0 1 1 11.2 3a7 7 0 0 0 9.8 9.8Z"/>"#
);
outline!(
    SUN,
    r#"<circle cx="12" cy="12" r="4"/><path d="M12 2v2m0 16v2M2 12h2m16 0h2M5 5l1 1m12 12 1 1M5 19l1-1M18 6l1-1"/>"#
);
