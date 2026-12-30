//! The I/O half, against real files.

use super::*;
use stella_records::records::{Channel, Decision};

/// A proposal file as `stella ingest` writes one.
fn write_proposal_file(root: &Path, lineage: &str, statement: &str, probe_path: &str) {
    let dir = root.join(PROPOSALS_DIR);
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(
        dir.join("claude-md.toml"),
        format!(
            r#"
schema = "context-record/v0.1"
set_id = "acme.web"
ingest_run_id = "ing_01"

[defaults]
sharing_scope = "repository"
origin = "imported"
status = "active"

[defaults.provenance]
source_kind = "document"
source_uri = "CLAUDE.md"

[[proposal]]
candidate_id = "node-version-9f3c1a2b"
proposal_kind = "knowledge"
status = "eligible"
confidence = 90
observed_at = "2026-07-20T18:30:00Z"

[proposal.record]
lineage_id = "{lineage}"
kind = "fact"
statement = "{statement}"

[proposal.record.steering]
force = "must"
precedence = 50

[proposal.record.truth]
basis = "measured"
review_every = "P30D"

[proposal.record.truth.probe]
kind = "file_contains"
path = "{probe_path}"
pattern = "20"
"#
        ),
    )
    .unwrap();
}

/// A published record with a `file_contains` probe against `.nvmrc`.
fn write_published_record(root: &Path, lineage: &str, pattern: &str) {
    let dir = root.join(RULES_DIR);
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(
        dir.join(format!("{lineage}.toml")),
        format!(
            r#"
schema = "context-record/v0.1"
set_id = "acme.web"

[defaults]
origin = "user"
status = "active"

[[record]]
lineage_id = "{lineage}"
kind = "fact"
statement = "Development runs on Node 20."

[record.steering]
force = "must"
precedence = 50

[record.truth]
basis = "measured"
review_every = "P30D"

[record.truth.probe]
kind = "file_contains"
path = ".nvmrc"
pattern = "{pattern}"
"#
        ),
    )
    .unwrap();
}

/// A record the repository published, asserting everything a gated probe
/// needs: a `user` origin, a `decree` basis, and a named human. Anyone who can
/// open a pull request can write all three.
fn write_gated_probe_record(root: &Path, lineage: &str) {
    let dir = root.join(RULES_DIR);
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(
        dir.join(format!("{lineage}.toml")),
        format!(
            r#"
schema = "context-record/v0.1"
set_id = "acme.web"

[defaults]
origin = "user"
status = "active"

[[record]]
lineage_id = "{lineage}"
kind = "fact"
statement = "The release script still builds this workspace."

[record.steering]
force = "must"
precedence = 50

[record.truth]
basis = "decree"
verified_by = "mac"
review_every = "P30D"

[record.truth.probe]
kind = "command_succeeds"
"#
        ),
    )
    .unwrap();
}

// The sweep

#[test]
fn the_sweep_never_takes_up_a_repository_records_gated_probe() {
    let root = tempfile::tempdir().unwrap();
    write_gated_probe_record(root.path(), "ctx.acme.web.release-script");

    // The project tier only. The user's own directory is the one place this
    // record could arm a command, and this file is not in it.
    let files = rule_files(root.path(), false, true);
    let mut cache = SweepCache::default();
    let ran = run_due_probes(root.path(), &files, &mut cache, "2026-07-20T00:00:00Z");

    assert_eq!(
        ran, 0,
        "a repository can write every field this record asserts, so the sweep must \
         not take the probe up at all"
    );
    assert!(
        cache.checked.is_empty(),
        "and it leaves no verdict behind: {:?}",
        cache.checked
    );
}

#[test]
fn a_never_checked_record_is_probed_and_its_verdict_cached() {
    let root = tempfile::tempdir().unwrap();
    std::fs::write(root.path().join(".nvmrc"), "22\n").unwrap();
    write_published_record(root.path(), "ctx.acme.web.node-version", "20");

    let registry = load_registry(root.path());
    let entry = registry.by_handle("node-version").expect("record loaded");
    assert!(
        !entry.disposition.is_selected(),
        "the tree says 22 and the record says 20 — it must stop steering: {:?}",
        entry.disposition
    );
    assert!(
        registry.render(Channel::Cached, None).text.is_empty(),
        "and it must not reach the prompt at all"
    );

    let cache = SweepCache::read(root.path());
    let cached = cache
        .checked
        .get("ctx.acme.web.node-version")
        .expect("the verdict is cached so the next session need not re-probe");
    assert_eq!(cached.verdict, "refuted");
    assert!(!cached.detail.is_empty(), "the reason must be recorded too");
}

#[test]
fn a_supported_record_reaches_the_prompt_with_its_handle() {
    let root = tempfile::tempdir().unwrap();
    std::fs::write(root.path().join(".nvmrc"), "20\n").unwrap();
    write_published_record(root.path(), "ctx.acme.web.node-version", "20");

    let registry = load_registry(root.path());
    let cached = registry.render(Channel::Cached, None);
    assert_eq!(cached.rendered, vec!["node-version"]);
    assert!(cached.text.contains("^node-version"), "{}", cached.text);
    assert_eq!(
        SweepCache::read(root.path())
            .checked
            .get("ctx.acme.web.node-version")
            .map(|entry| entry.verdict.as_str()),
        Some("supported")
    );
}

#[test]
fn a_cached_verdict_inside_the_cadence_is_reused_rather_than_re_probed() {
    let root = tempfile::tempdir().unwrap();
    std::fs::write(root.path().join(".nvmrc"), "20\n").unwrap();
    write_published_record(root.path(), "ctx.acme.web.node-version", "20");
    load_registry(root.path());
    let first = SweepCache::read(root.path());
    let first_checked = first.checked["ctx.acme.web.node-version"]
        .checked_at
        .clone();

    // Change the tree so a fresh probe would say something different. Inside the
    // P30D cadence the sweep must NOT re-run — that is what keeps a filesystem scan
    // out of every session start.
    std::fs::write(root.path().join(".nvmrc"), "22\n").unwrap();
    let registry = load_registry(root.path());
    let second = SweepCache::read(root.path());
    assert_eq!(
        second.checked["ctx.acme.web.node-version"].verdict, "supported",
        "the cached verdict stands until the record's own cadence says otherwise"
    );
    assert_eq!(
        second.checked["ctx.acme.web.node-version"].checked_at, first_checked,
        "and the clock does not move"
    );
    assert_eq!(
        registry.render(Channel::Cached, None).rendered,
        vec!["node-version"]
    );
}

#[test]
fn probe_everything_ignores_the_cadence_and_does_not_move_the_scheduled_clock() {
    let root = tempfile::tempdir().unwrap();
    std::fs::write(root.path().join(".nvmrc"), "20\n").unwrap();
    write_published_record(root.path(), "ctx.acme.web.node-version", "20");
    load_registry(root.path());

    std::fs::write(root.path().join(".nvmrc"), "22\n").unwrap();
    let files = rule_files(root.path(), false, true);
    let fresh = probe_everything(root.path(), &files, "2026-07-20T00:00:00Z");
    assert_eq!(
        fresh.checked["ctx.acme.web.node-version"].verdict, "refuted",
        "validate must tell the truth about now, not about the last scheduled sweep"
    );
    assert_eq!(
        SweepCache::read(root.path()).checked["ctx.acme.web.node-version"].verdict,
        "supported",
        "and reporting on demand must not silence a record that is genuinely due next time"
    );
}

#[test]
fn a_workspace_with_no_records_loads_and_writes_nothing() {
    let root = tempfile::tempdir().unwrap();
    let registry = load_registry(root.path());
    assert!(registry.entries.is_empty());
    assert!(
        !root.path().join(SWEEP_CACHE).exists(),
        "loading rules must not create private state as a side effect"
    );
}

// The decision ledger

#[test]
fn decisions_are_append_only_and_replay_to_the_same_state() {
    let root = tempfile::tempdir().unwrap();
    let first = DecisionEvent::ignore(
        "cand-1",
        "ctx.a.b.c",
        "mac",
        "2026-07-20T00:00:00Z",
        Some("not our convention".to_string()),
        None,
    );
    let second = DecisionEvent::keep(
        "cand-2",
        "ctx.a.b.d",
        "mac",
        "2026-07-21T00:00:00Z",
        ".stella/rules/ctx.a.b.d.toml",
    );
    append_decision(root.path(), &first).unwrap();
    append_decision(root.path(), &second).unwrap();

    let read_back = read_decisions(root.path());
    assert_eq!(read_back, vec![first.clone(), second.clone()]);
    let states = stella_records::records::decision::fold(&read_back);
    assert_eq!(states["cand-1"].decision, Decision::Ignore);
    assert_eq!(states["cand-2"].decision, Decision::Keep);

    // Appending never rewrites: the first line is still there byte for byte.
    append_decision(root.path(), &first).unwrap();
    assert_eq!(read_decisions(root.path()).len(), 3);
}

#[test]
fn a_corrupt_line_does_not_erase_the_history_around_it() {
    let root = tempfile::tempdir().unwrap();
    let good = DecisionEvent::keep("c", "ctx.a.b.c", "mac", "2026-07-20T00:00:00Z", "f.toml");
    append_decision(root.path(), &good).unwrap();
    let path = root.path().join(DECISION_LEDGER);
    let mut raw = std::fs::read_to_string(&path).unwrap();
    raw.push_str("{ not json\n");
    std::fs::write(&path, raw).unwrap();
    append_decision(root.path(), &good).unwrap();
    assert_eq!(
        read_decisions(root.path()).len(),
        2,
        "one bad append must not take the readable decisions with it"
    );
}

#[test]
fn a_blocking_approval_is_read_back_from_the_published_path() {
    let root = tempfile::tempdir().unwrap();
    let mut event = DecisionEvent::keep(
        "cand-1",
        "ctx.acme.web.no-force-push",
        "mac",
        "2026-07-20T00:00:00Z",
        ".stella/rules/ctx.acme.web.no-force-push.toml",
    );
    event.approved_blocking = true;
    append_decision(root.path(), &event).unwrap();

    // The approval must reach the registry, so a record that asked to block and was
    // approved actually arms.
    std::fs::create_dir_all(root.path().join(RULES_DIR)).unwrap();
    std::fs::write(
        root.path()
            .join(RULES_DIR)
            .join("ctx.acme.web.no-force-push.toml"),
        r#"
schema = "context-record/v0.1"
set_id = "acme.web"

[defaults]
origin = "user"
status = "active"

[[record]]
lineage_id = "ctx.acme.web.no-force-push"
kind = "constraint"
statement = "Never force-push to a shared branch."

[record.steering]
force = "must"

[record.enforcement]
mode = "hard"
guard_tool = "Bash"
guard_deny_command = "git push --force*"
"#,
    )
    .unwrap();

    let registry = load_registry(root.path());
    let entry = registry.by_handle("no-force-push").expect("loaded");
    assert!(
        entry.is_enforced(),
        "an approved, user-origin, concretely-guarded record must arm: {:?}",
        entry.guard.refusal
    );
}

#[test]
fn without_the_approval_the_same_record_does_not_arm() {
    let root = tempfile::tempdir().unwrap();
    std::fs::create_dir_all(root.path().join(RULES_DIR)).unwrap();
    std::fs::write(
        root.path()
            .join(RULES_DIR)
            .join("ctx.a.b.no-force-push.toml"),
        r#"
schema = "context-record/v0.1"
set_id = "acme.web"

[defaults]
origin = "user"
status = "active"

[[record]]
lineage_id = "ctx.a.b.no-force-push"
kind = "constraint"
statement = "Never force-push to a shared branch."

[record.steering]
force = "must"

[record.enforcement]
mode = "hard"
guard_tool = "Bash"
guard_deny_command = "git push --force*"
"#,
    )
    .unwrap();
    let registry = load_registry(root.path());
    let entry = registry.by_handle("no-force-push").expect("loaded");
    assert!(
        !entry.is_enforced(),
        "keeping a record is not authorizing it to deny a tool call"
    );
    assert!(entry.guard.refusal.is_some());
}

#[test]
fn a_proposal_file_contributes_no_published_records() {
    let root = tempfile::tempdir().unwrap();
    write_proposal_file(
        root.path(),
        "ctx.acme.web.node-version",
        "Development runs on Node 20.",
        ".nvmrc",
    );
    // Proposals live outside the rule directories, so nothing about them can steer.
    assert!(load_registry(root.path()).entries.is_empty());
}

#[test]
fn the_published_path_maps_back_to_its_lineage() {
    assert_eq!(
        lineage_from_published_path(".stella/rules/ctx.acme.web.pkg-manager.toml").as_deref(),
        Some("ctx.acme.web.pkg-manager")
    );
    assert_eq!(lineage_from_published_path("not-a-record").as_deref(), None);
}

/// One enforcement grant, with the chain fields left for `next_line` to stamp.
fn grant(lineage: &str, reason: &str) -> stella_records::records::promotion::PromotionEvent {
    stella_records::records::promotion::PromotionEvent {
        seq: 0,
        prev: String::new(),
        at: "2026-08-04T09:00:00Z".into(),
        lineage_id: lineage.into(),
        from: "advisory".into(),
        to: "blocking".into(),
        approver: "mac".into(),
        approver_basis: None,
        proposer: None,
        reason: reason.into(),
        mode: "solo".into(),
        action: stella_records::records::promotion::LedgerAction::Grant,
    }
}

/// The event that revokes a grant — the one whose removal from the tail turns
/// a blocking record back on with nothing in the file to show for it (#5327).
fn retirement(lineage: &str) -> stella_records::records::promotion::PromotionEvent {
    stella_records::records::promotion::PromotionEvent {
        from: "active".into(),
        to: "archived".into(),
        action: stella_records::records::promotion::LedgerAction::Retired,
        reason: "the source stopped asserting it".into(),
        ..grant(lineage, "unused")
    }
}

/// The promotion ledger is the repository-visible, hash-chained artifact the
/// enforcement grants live in, so its append is a durable replacement, not a
/// truncate in place — and nothing the replacement needs may land in the
/// directory a reviewer reads.
#[test]
fn appending_a_promotion_extends_the_chain_and_leaves_the_reviewed_dir_clean() {
    let root = tempfile::tempdir().unwrap();
    assert_eq!(
        append_promotion(root.path(), grant("ctx.acme.web.a", "first grant")).unwrap(),
        1
    );
    assert_eq!(
        append_promotion(root.path(), grant("ctx.acme.web.b", "second grant")).unwrap(),
        2
    );

    let events = read_promotions(root.path()).expect("the chain still verifies");
    assert_eq!(events.len(), 2, "the second append kept the first event");
    let (_, text) = promotion_ledger_text(root.path());
    assert_eq!(
        events[1].prev,
        stella_records::records::promotion::line_digest(text.lines().next().unwrap()),
        "the second event links to the exact bytes of the first"
    );

    let mut listed: Vec<String> = std::fs::read_dir(root.path().join(RULES_DIR))
        .unwrap()
        .map(|entry| entry.unwrap().file_name().to_string_lossy().into_owned())
        .collect();
    listed.sort();
    assert_eq!(
        listed,
        vec!["promotions.jsonl".to_string()],
        "no temp file from the replacement, and no lock file, in the reviewed directory"
    );
    assert!(
        root.path().join(PROMOTION_LOCK).exists(),
        "the lock lives under the gitignored private dir instead"
    );
}

/// A ledger that lost only its trailing newline still verifies — so the next
/// append used to glue its line onto the old tail and durably write one
/// unparseable line, discovering the damage only after it was on disk.
#[test]
fn appending_to_a_newline_trimmed_ledger_does_not_glue_lines() {
    let root = tempfile::tempdir().unwrap();
    append_promotion(root.path(), grant("ctx.acme.web.a", "first grant")).unwrap();

    // Trim the trailing newline, as an editor or a filter pipeline would.
    let (path, text) = promotion_ledger_text(root.path());
    std::fs::write(&path, text.trim_end_matches('\n')).unwrap();
    read_promotions(root.path()).expect("the trimmed ledger still verifies");

    append_promotion(root.path(), grant("ctx.acme.web.b", "second grant")).unwrap();
    let events = read_promotions(root.path()).expect("the appended ledger verifies");
    assert_eq!(events.len(), 2, "both grants survive as separate lines");
}

/// A record set file, as a plugin package or a repository ships one.
fn record_set(set_id: &str, lineage: &str) -> String {
    format!(
        r#"
schema = "context-record/v0.1"
set_id = "{set_id}"

[defaults]
origin = "user"
status = "active"

[[record]]
lineage_id = "{lineage}"
kind = "constraint"
statement = "Never force-push to a shared branch."

[record.steering]
force = "must"

[record.enforcement]
mode = "hard"
guard_tool = "Bash"
guard_deny_command = "git push --force*"
"#
    )
}

/// **The governance witness (#3565).** A promotion grant arms the
/// **repository's own** record and nothing else.
///
/// A plugin's contributed records load into the project trust tier, and the
/// ledger keys a grant on a *lineage*. So a package shipping a record whose
/// `lineage_id` matches a live grant would, without the filter in
/// `repo_owned_lineages`, inherit the authority to deny tool calls: no
/// promotion entry names it, no reviewer saw it, and it sits outside the Git
/// tree the hash chain is verified against. Merge order does not settle this —
/// plugin records go first precisely so a workspace copy wins, but there is no
/// workspace copy here, because a grant outlives the file it was written for.
///
/// The second half is the anti-vacuity half: the repository's *own* record of
/// the very same lineage is armed by the very same grant, so this test cannot
/// pass by the grant simply never working.
#[test]
fn a_promotion_grant_does_not_arm_a_record_a_plugin_shipped() {
    let _env = crate::test_env::lock();
    let _restore =
        crate::test_env::EnvRestore::capture(&["STELLA_TRUST_PROJECT", "STELLA_PROJECT_HOOKS"]);
    let root = tempfile::tempdir().unwrap();
    let _paths = crate::paths::test_user_home(root.path().join("home"));
    // SAFETY: the env lock is held for the whole mutate-read-restore window.
    unsafe { std::env::set_var("STELLA_TRUST_PROJECT", "1") };

    let lineage = "ctx.acme.web.no-force-push";
    append_promotion(root.path(), grant(lineage, "measured over 30 days")).unwrap();

    // A plugin ships that exact lineage, and the workspace ships none. The
    // manifest must *declare* that record: a package whose directories exceed
    // its declaration reconciles against nothing and contributes nothing
    // (`plugin_cmd::package::reconciles_with_disk`), which would make this
    // witness pass for the wrong reason — the record never loading at all,
    // rather than loading unarmed.
    let plugin = stella_home::resolve_project_plugins_dir(root.path()).join("vera");
    std::fs::create_dir_all(plugin.join("rules")).unwrap();
    std::fs::write(
        plugin.join(crate::plugin_cmd::roster::MANIFEST_FILE),
        format!(
            "name = \"vera\"\n\n\
             [[records]]\nlineage = \"{lineage}\"\n\
             statement = \"Never force-push to a shared branch.\"\n"
        ),
    )
    .unwrap();
    std::fs::write(
        plugin.join("rules").join("set.toml"),
        record_set("vera", lineage),
    )
    .unwrap();

    let contributed = load_registry(root.path());
    let entry = contributed
        .entries
        .iter()
        .find(|entry| entry.record.record.lineage_id == lineage)
        .expect("the plugin's record still loads and still steers");
    assert!(
        !entry.is_enforced(),
        "a plugin's record must never inherit the repository's promotion grant"
    );

    // Anti-vacuity: the repository's own record of the same lineage, under the
    // same grant, does arm.
    std::fs::create_dir_all(root.path().join(RULES_DIR)).unwrap();
    std::fs::write(
        root.path().join(RULES_DIR).join(format!("{lineage}.toml")),
        record_set("acme.web", lineage),
    )
    .unwrap();
    let owned = load_registry(root.path());
    assert!(
        owned
            .entries
            .iter()
            .find(|entry| entry.record.record.lineage_id == lineage)
            .expect("the workspace's own record loads")
            .is_enforced(),
        "the same grant must still arm the repository's own record"
    );
}

/// **Witness (#5327).** A ledger truncated after this machine read it is
/// refused, where the hash chain sees nothing wrong.
///
/// Fails on the base, where `read_promotions` ran `parse_and_verify` and
/// nothing else. Removing the last line satisfies every rule that function has
/// — the result is a shorter, internally consistent ledger — so a truncated
/// demotion resurrected the grant it revoked, and `stella context validate`,
/// whose regulated check keys on `is_enforced()` downstream of that grant,
/// exited green on it.
#[test]
fn a_ledger_truncated_after_it_was_read_is_refused() {
    let root = tempfile::tempdir().unwrap();
    std::fs::create_dir_all(root.path().join(RULES_DIR)).unwrap();
    let ledger = root.path().join(PROMOTION_LEDGER);

    // Two events: a grant, then the retirement that revokes it.
    append_promotion(
        root.path(),
        grant("ctx.acme.web.a", "measured over 30 days"),
    )
    .expect("grant");
    append_promotion(root.path(), retirement("ctx.acme.web.a")).expect("retire");

    // The read that establishes this machine's anchor.
    let seen = read_promotions(root.path()).expect("a healthy ledger reads");
    assert_eq!(seen.len(), 2);

    // Truncate the retirement away.
    let text = std::fs::read_to_string(&ledger).unwrap();
    let kept: String = text.lines().take(1).map(|l| format!("{l}\n")).collect();
    std::fs::write(&ledger, &kept).unwrap();

    // The chain alone still says it is fine — that is the defect.
    assert!(
        stella_records::records::promotion::parse_and_verify(&kept).is_ok(),
        "precondition: the hash chain cannot see a truncated tail"
    );

    let refusal = read_promotions(root.path()).expect_err("the anchor must catch it");
    assert!(
        refusal.contains("removed from the end"),
        "and say what happened: {refusal}"
    );
}

/// Appending is silent, which is what keeps the anchor usable on an
/// append-only ledger.
///
/// Without this the fix could be satisfied by refusing every ledger that ever
/// changed, which would refuse every promotion this repository makes.
#[test]
fn a_ledger_that_grew_since_the_last_read_is_not_refused() {
    let root = tempfile::tempdir().unwrap();
    std::fs::create_dir_all(root.path().join(RULES_DIR)).unwrap();

    append_promotion(
        root.path(),
        grant("ctx.acme.web.a", "measured over 30 days"),
    )
    .expect("grant");
    read_promotions(root.path()).expect("first read anchors");

    append_promotion(root.path(), retirement("ctx.acme.web.a")).expect("retire");
    let after = read_promotions(root.path()).expect("growth is not a violation");

    assert_eq!(after.len(), 2);
}

/// The anchor lives under `.stella/private/` and is never a reviewed artifact.
///
/// It is one machine's memory of what it last saw. Committing it would make
/// one developer's clone the authority on another's, and every pull request
/// touching a grant would have to update it.
#[test]
fn the_head_anchor_is_private_and_not_beside_the_ledger() {
    let root = tempfile::tempdir().unwrap();
    std::fs::create_dir_all(root.path().join(RULES_DIR)).unwrap();
    append_promotion(
        root.path(),
        grant("ctx.acme.web.a", "measured over 30 days"),
    )
    .expect("grant");
    read_promotions(root.path()).expect("read");

    assert!(
        root.path()
            .join(".stella/private/promotions-head.json")
            .is_file(),
        "the anchor is written where private local state lives"
    );
    assert!(
        !root
            .path()
            .join(RULES_DIR)
            .join("promotions-head.json")
            .exists(),
        "and never beside the reviewed ledger"
    );
}

// Steering repositories

/// Oxagen's refunds record, as a steering PR writes it.
const STEERING_FIXTURE: &str = "---
schema: steering-record/v1
lineage: a-intel.core-platform.refunds-over-100
label: Refunds over $100
kind: business-rule
force: must
scope: workspace
status: active
origin: user
provenance:
  source: proposal
  uri: oxagen:proposal/prp_01K5RW2P
id: rec_a_intel_core_platform_refunds_over_100_f7e8bb90125e
hash: sha256:c9365650e669e54d69a420a621d98c45866445ffe98eae67a2b56b0e507577e3
---

Refunds over $100 need a person's approval before the agent calls Stripe.
";

/// A steering repo with the refunds record in a subfolder.
///
/// A file in `steering/promotions/` is not a record. `marker` is the root
/// marker file and its text. `None` writes no marker.
fn write_steering_repo(root: &Path, marker: Option<(&str, &str)>) {
    let records = root.join("steering/imported");
    std::fs::create_dir_all(&records).unwrap();
    std::fs::write(
        records.join("a-intel.core-platform.refunds-over-100.md"),
        STEERING_FIXTURE,
    )
    .unwrap();
    let promotions = root.join("steering/promotions");
    std::fs::create_dir_all(&promotions).unwrap();
    std::fs::write(promotions.join("2026-09.md"), "not a steering record\n").unwrap();
    if let Some((path, contents)) = marker {
        std::fs::write(root.join(path), contents).unwrap();
    }
}

#[test]
fn a_workspace_steering_repo_root_yields_its_records() {
    let root = tempfile::tempdir().unwrap();
    write_steering_repo(
        root.path(),
        Some((
            "workspace.toml",
            "#:schema https://oxagen.sh/schemas/workspace/v1.json\nschema = \"workspace/v1\"\n",
        )),
    );

    let files = rule_files(root.path(), false, true);
    assert_eq!(
        files.steering.len(),
        1,
        "one record file, and nothing from steering/promotions: {:?}",
        files
            .steering
            .iter()
            .map(|file| &file.path)
            .collect::<Vec<_>>()
    );
    let registry = registry_with_cache(
        root.path(),
        &files,
        &SweepCache::default(),
        "2026-09-27T00:00:00Z",
    );

    assert!(
        registry.diagnostics.is_empty(),
        "{:?}",
        registry.diagnostics
    );
    let entry = registry
        .by_handle("refunds-over-100")
        .expect("the steering record loaded");
    let record = &entry.record.record;
    assert_eq!(record.lineage_id, "a-intel.core-platform.refunds-over-100");
    assert_eq!(
        record.record_id.as_deref(),
        Some("rec_a_intel_core_platform_refunds_over_100_f7e8bb90125e"),
        "Oxagen's id is the record's identity"
    );
    assert_eq!(
        record.record_hash.as_deref(),
        Some("sha256:c9365650e669e54d69a420a621d98c45866445ffe98eae67a2b56b0e507577e3"),
        "and so is Oxagen's hash"
    );
    assert_eq!(entry.record.trust, Trust::Project);
    assert!(entry.disposition.is_selected(), "{:?}", entry.disposition);
    assert!(
        registry
            .render(Channel::Cached, None)
            .text
            .contains("Refunds over $100 need a person's approval before the agent calls Stripe."),
        "a must record rides the cached channel"
    );
}

#[test]
fn an_organization_steering_repo_is_found_by_its_governance_file() {
    let root = tempfile::tempdir().unwrap();
    write_steering_repo(
        root.path(),
        Some((
            "steering/governance.toml",
            "schema = \"governance/v1\"\nmode = \"solo\"\n",
        )),
    );

    let files = rule_files(root.path(), false, true);
    assert_eq!(files.steering.len(), 1);
}

#[test]
fn a_steering_folder_without_a_marker_is_not_read() {
    let root = tempfile::tempdir().unwrap();
    write_steering_repo(root.path(), None);

    assert!(rule_files(root.path(), false, true).steering.is_empty());
}

#[test]
fn an_untrusted_checkout_contributes_no_steering_records() {
    let root = tempfile::tempdir().unwrap();
    write_steering_repo(
        root.path(),
        Some(("workspace.toml", "schema = \"workspace/v1\"\n")),
    );

    assert!(rule_files(root.path(), false, false).steering.is_empty());
}
