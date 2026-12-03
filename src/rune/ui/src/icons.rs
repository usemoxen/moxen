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
outline!(RIGHT, r#"<path d="m9 6 6 6-6 6"/>"#);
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
