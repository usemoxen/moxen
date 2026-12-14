//! Glyphs the composer's pickers and the command palette add to the shared
//! set: mode marks, permission marks and the palette's row tiles. Drawn in the
//! same 24-unit outline style as [`moxen_ui::icons`].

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
    BUILD,
    r#"<path d="M14.5 3.5 20 9l-2.5 2.5-5.5-5.5z"/><path d="M12 8 3.5 16.5 7.5 20.5 16 12"/><path d="M3 21l1.5-4.5"/>"#
);
outline!(
    RESEARCH,
    r#"<path d="M3.5 13.5 15 9l3 6-11 4.5z"/><path d="M12.5 18.5 15 22"/><path d="m15 9 2-2"/>"#
);
outline!(
    ORCHESTRATE,
    r#"<circle cx="12" cy="4.5" r="2"/><circle cx="5" cy="19.5" r="2"/><circle cx="19" cy="19.5" r="2"/><path d="M12 6.5v6m0 0-5.5 5.5M12 12.5l5.5 5.5"/>"#
);
outline!(
    REVIEW,
    r#"<path d="M4 8.5V5h3.5M16.5 5H20v3.5M20 15.5V19h-3.5M7.5 19H4v-3.5"/><path d="M8.5 12h7"/>"#
);
outline!(
    SUPERVISE,
    r#"<path d="M9 12V5.2a1.6 1.6 0 0 1 3.2 0V11m0 0V4.4a1.6 1.6 0 0 1 3.2 0V11m0 0V6.6a1.6 1.6 0 0 1 3.2 0V15a6 6 0 0 1-6 6h-.7a5 5 0 0 1-4-2l-3-3.9a1.7 1.7 0 0 1 2.6-2.1L9 15"/>"#
);
outline!(
    AUTO_EDITS,
    r#"<path d="M4 20h4L20 8l-4-4L4 16z"/><path d="m14 6 4 4"/><path d="M4 20h16"/>"#
);
outline!(
    AUTO,
    r#"<path d="M12 3.5v17M6.5 8h11"/><path d="M6.5 8 3 14h7zM17.5 8 21 14h-7z"/>"#
);
outline!(
    FULL_ACCESS,
    r#"<path d="M12 3.2 19 6v6c0 4.2-3 7.3-7 9-4-1.7-7-4.8-7-9V6z"/><path d="M12 9v4"/><path d="M12 16h.01"/>"#
);
outline!(
    COMMAND,
    r#"<rect x="3" y="4" width="18" height="16" rx="4"/><path d="m9 10 2.5 2L9 14"/>"#
);

outline!(
    THREAD,
    r#"<path d="M20 15a3 3 0 0 1-3 3H9l-5 3V6a3 3 0 0 1 3-3h10a3 3 0 0 1 3 3z"/>"#
);
outline!(
    NEW_THREAD,
    r#"<path d="M20 15a3 3 0 0 1-3 3H9l-5 3V6a3 3 0 0 1 3-3h6"/><path d="M18 3v6m-3-3h6"/>"#
);
outline!(
    COMPACT,
    r#"<path d="M9 4H5a1 1 0 0 0-1 1v4M15 4h4a1 1 0 0 1 1 1v4M20 15v4a1 1 0 0 1-1 1h-4M9 20H5a1 1 0 0 1-1-1v-4"/><path d="M9 12h6"/>"#
);
outline!(
    TERMINAL,
    r#"<rect x="3" y="4" width="18" height="16" rx="2"/><path d="m7.5 9.5 2.5 2.5-2.5 2.5M12.5 15H16"/>"#
);
outline!(
    PANEL,
    r#"<rect x="3" y="4" width="18" height="16" rx="2"/><path d="M14 4v16"/>"#
);
outline!(
    BOOK,
    r#"<path d="M4 4.5A2.5 2.5 0 0 1 6.5 2H20v20H6.5A2.5 2.5 0 0 1 4 19.5z"/><path d="M4 17.5h16"/>"#
);
outline!(
    COMPASS,
    r#"<circle cx="12" cy="12" r="9"/><path d="m15.5 8.5-2 5-5 2 2-5z"/>"#
);
outline!(BOLT, r#"<path d="M13 2 4.5 13.5H11l-1 8.5 8.5-11.5H12z"/>"#);

outline!(
    FILE,
    r#"<path d="M14 3H7a2 2 0 0 0-2 2v14a2 2 0 0 0 2 2h10a2 2 0 0 0 2-2V8z"/><path d="M14 3v5h5"/>"#
);
outline!(
    FILE_PLUS,
    r#"<path d="M14 3H7a2 2 0 0 0-2 2v14a2 2 0 0 0 2 2h10a2 2 0 0 0 2-2v-9"/><path d="M14 3v5h5"/><path d="M17 3v6h6M20 6h-6"/>"#
);
outline!(
    SHIELD,
    r#"<path d="M12 3.2 19 6v6c0 4.2-3 7.3-7 9-4-1.7-7-4.8-7-9V6z"/><path d="m9 12 2 2 4-4"/>"#
);
outline!(ARROW_DOWN, r#"<path d="M12 4v16m-7-7 7 7 7-7"/>"#);
outline!(
    STOP,
    r#"<rect x="7" y="7" width="10" height="10" rx="2" fill="currentColor" stroke="none"/>"#
);
outline!(
    ROTATE,
    r#"<path d="M4 10a8 8 0 0 1 13.5-3.5L20 9"/><path d="M20 4v5h-5"/><path d="M20 14a8 8 0 0 1-13.5 3.5L4 15"/><path d="M4 20v-5h5"/>"#
);
outline!(
    CLOCK,
    r#"<circle cx="12" cy="12" r="9"/><path d="M12 7v5l3 2"/>"#
);
outline!(
    BRANCH,
    r#"<circle cx="6" cy="5" r="2"/><circle cx="6" cy="19" r="2"/><circle cx="18" cy="8" r="2"/><path d="M6 7v10M18 10c0 4-4 3-6 5"/>"#
);
outline!(
    VIDEO,
    r#"<rect x="2.5" y="5" width="19" height="14" rx="2.5"/><path d="M10 9.5 15 12l-5 2.5z"/>"#
);
outline!(
    AUDIO,
    r#"<path d="M4 10v4M8 7v10M12 4v16M16 7v10M20 10v4"/>"#
);
