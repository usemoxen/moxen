//! The block's own tests: the shape it writes, the shapes it refuses, and the
//! reply it splits.

use super::*;

fn role_of(label: &str) -> Role {
    role("claudeAgent", "opus-5-5", Some("high"), label)
}

fn plan() -> PlanBlock {
    PlanBlock {
        version: VERSION,
        plan: "plan_7f2c".into(),
        question: "Compare webhook signature libraries and how they treat replays".into(),
        areas: vec![Area {
            title: "Signing and verification".into(),
            covers: "How each library signs a body and verifies a signature.".into(),
            role: role_of("Opus 5.5"),
        }],
        critics: vec![Critic {
            lens: "Evidence".into(),
            covers: "Are the claims backed by the code or by a doc?".into(),
            role: role_of("Opus 5.5"),
        }],
        finalizer: Role {
            provider: "claudeAgent".into(),
            model: "sonnet-5-5".into(),
            effort: Some("medium".into()),
            label: "Sonnet 5.5".into(),
        },
        finalizer_covers: "Writes the answer from the validated reports only.".into(),
        budget: Budget {
            threads: 6,
            tokens: "≈ 940k".into(),
        },
    }
}

#[test]
fn a_plan_survives_being_written_as_a_fence_and_read_back() {
    let plan = plan();
    let fence = plan.fence();
    assert!(fence.starts_with("```moxen-research-plan\n"));
    assert!(fence.ends_with("\n```"));
    let segments = split(&fence);
    assert_eq!(segments.len(), 1, "the fence is the whole reply");
    match &segments[0] {
        Segment::Plan(read) => assert_eq!(**read, plan),
        Segment::Text(text) => panic!("the fence read as text: {text}"),
    }
}

#[test]
fn a_reply_splits_at_its_plan_and_keeps_the_paragraphs_either_side() {
    let reply = format!(
        "I'll split this into three areas and a critic.\n\n{}\n\nApprove it and I'll start.",
        plan().fence()
    );
    let segments = split(&reply);
    assert_eq!(segments.len(), 3, "{segments:#?}");
    match (&segments[0], &segments[1], &segments[2]) {
        (Segment::Text(before), Segment::Plan(read), Segment::Text(after)) => {
            assert!(before.contains("I'll split this into three areas"));
            assert!(!before.contains(LANGUAGE));
            assert_eq!(read.plan, "plan_7f2c");
            assert!(after.contains("Approve it and I'll start."));
        }
        other => panic!("unexpected segments: {other:#?}"),
    }
}

#[test]
fn a_reply_with_no_fence_is_one_run_of_text() {
    let segments = split("Just prose, with a `code span` and nothing else.");
    assert_eq!(
        segments,
        vec![Segment::Text(
            "Just prose, with a `code span` and nothing else."
        )]
    );
}

#[test]
fn a_block_this_client_cannot_read_stays_code() {
    let fences = [
        // A version from the future.
        "```moxen-research-plan\n{\"version\": 2, \"plan\": \"plan_1\"}\n```",
        // Bad JSON.
        "```moxen-research-plan\n{ nope }\n```",
        // No id: the server issues it, so a plan without one cannot be approved.
        "```moxen-research-plan\n{\"version\": 1, \"question\": \"q\"}\n```",
        // No areas.
        "```moxen-research-plan\n{\"version\": 1, \"plan\": \"p\", \"question\": \"q\", \"areas\": []}\n```",
    ];
    for fence in fences {
        match split(fence).as_slice() {
            [Segment::Text(text)] => assert!(text.contains(LANGUAGE), "{fence}"),
            other => panic!("{fence} read as {other:#?}"),
        }
    }
}

#[test]
fn a_fence_still_open_is_code_until_it_closes() {
    let streaming = format!(
        "Here is the plan.\n```moxen-research-plan\n{}",
        plan().to_json().lines().next().unwrap_or_default()
    );
    match split(&streaming).as_slice() {
        [Segment::Text(text)] => assert!(text.contains("Here is the plan.")),
        other => panic!("{other:#?}"),
    }
}

#[test]
fn a_reply_over_the_size_cap_is_text_rather_than_a_block() {
    let mut big = plan();
    big.question = "x".repeat(BYTES);
    match split(&big.fence()).as_slice() {
        [Segment::Text(_)] => {}
        other => panic!("{other:#?}"),
    }
}
