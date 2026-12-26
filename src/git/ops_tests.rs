//! Standalone, single-scenario end-to-end tests covering all Git operations exposed by the app.

use super::*;

pub(crate) fn init_repo(dir: &tempfile::TempDir) -> String {
    let root = dir.path().to_str().unwrap().to_string();
    run(&root, &["init", "-b", "main"]).unwrap();
    run(&root, &["config", "user.name", "Test User"]).unwrap();
    run(&root, &["config", "user.email", "test@example.com"]).unwrap();
    root
}

pub(crate) fn commit_file(root: &str, rel: &str, content: &str, msg: &str) -> String {
    let full = Path::new(root).join(rel);
    if let Some(parent) = full.parent() {
        std::fs::create_dir_all(parent).unwrap();
    }
    std::fs::write(&full, content).unwrap();
    run(root, &["add", "--", rel]).unwrap();
    run(root, &["commit", "-m", msg]).unwrap();
    head_sha(root).unwrap()
}

fn seed_bare_remote() -> (tempfile::TempDir, String, tempfile::TempDir, String) {
    let base = tempfile::tempdir().unwrap();
    let bare = base.path().join("origin.git");
    std::fs::create_dir_all(&bare).unwrap();
    let bare_str = bare.to_str().unwrap().to_string();
    run(&bare_str, &["init", "--bare", "-b", "main"]).unwrap();

    let seed = tempfile::tempdir().unwrap();
    let seed_root = init_repo(&seed);
    commit_file(&seed_root, "README.md", "v1\n", "initial");
    commit_file(&seed_root, "src/lib.rs", "pub fn a() {}\n", "add lib");
    run(&seed_root, &["remote", "add", "--", "origin", &bare_str]).unwrap();
    run_network_action(
        &seed_root,
        &["push", "--set-upstream", "--", "origin", "refs/heads/main:refs/heads/main"],
    )
    .unwrap();
    (base, bare_str, seed, seed_root)
}

// ============================================================================
// 1. Init, Clone & Remotes
// ============================================================================

#[test]
fn op_init_with_custom_default_branch() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().to_str().unwrap();
    run(root, &["init", "-b", "trunk"]).unwrap();
    assert!(is_own_git_repo_root(root));
    assert_eq!(current_branch(root).as_deref(), Some("trunk"));
}

#[test]
fn op_clone_full_repository() {
    let (base, bare_str, _seed, _seed_root) = seed_bare_remote();
    let dest = base.path().join("full");
    run_network_action(base.path().to_str().unwrap(), &["clone", "--", &bare_str, dest.to_str().unwrap()]).unwrap();
    assert_eq!(current_branch(dest.to_str().unwrap()).as_deref(), Some("main"));
    assert_eq!(load(dest.to_str().unwrap()).unwrap().commits.len(), 2);
}

#[test]
fn op_clone_specific_branch() {
    let (base, bare_str, _seed, seed_root) = seed_bare_remote();
    run(&seed_root, &["switch", "-c", "feature/demo"]).unwrap();
    commit_file(&seed_root, "feat.txt", "demo\n", "feature commit");
    run_network_action(
        &seed_root,
        &["push", "--set-upstream", "--", "origin", "refs/heads/feature/demo:refs/heads/feature/demo"],
    )
    .unwrap();

    let dest = base.path().join("on-feature");
    run_network_action(
        base.path().to_str().unwrap(),
        &["clone", "--branch=feature/demo", "--", &bare_str, dest.to_str().unwrap()],
    )
    .unwrap();
    assert_eq!(current_branch(dest.to_str().unwrap()).as_deref(), Some("feature/demo"));
}

#[test]
fn op_clone_shallow_depth_one() {
    let (base, bare_str, _seed, _seed_root) = seed_bare_remote();
    let dest = base.path().join("shallow");
    let file_url = format!("file://{bare_str}");
    run_network_action(
        base.path().to_str().unwrap(),
        &["clone", "--depth", "1", "--", &file_url, dest.to_str().unwrap()],
    )
    .unwrap();
    assert_eq!(load(dest.to_str().unwrap()).unwrap().commits.len(), 1);
}

#[test]
fn op_clone_sparse_checkout() {
    let (base, bare_str, _seed, _seed_root) = seed_bare_remote();
    let dest = base.path().join("sparse");
    run_network_action(
        base.path().to_str().unwrap(),
        &["clone", "--sparse", "--", &bare_str, dest.to_str().unwrap()],
    )
    .unwrap();
    assert!(dest.join("README.md").exists());
}

#[test]
fn op_remote_add_set_url_and_remove() {
    let dir = tempfile::tempdir().unwrap();
    let root = init_repo(&dir);
    run(&root, &["remote", "add", "--", "mirror", "https://github.com/org/one.git"]).unwrap();
    assert_eq!(remote_url(&root, "mirror"), "https://github.com/org/one.git");
    run(&root, &["remote", "set-url", "--", "mirror", "https://gitlab.example.com/org/two.git"]).unwrap();
    assert_eq!(remote_url(&root, "mirror"), "https://gitlab.example.com/org/two.git");
    run(&root, &["remote", "remove", "--", "mirror"]).unwrap();
    assert!(remote_url(&root, "mirror").is_empty());
}

#[test]
fn op_remote_prune_removes_stale_tracking_refs() {
    let (base, bare_str, _seed, seed_root) = seed_bare_remote();
    run(&seed_root, &["switch", "-c", "temp-branch"]).unwrap();
    commit_file(&seed_root, "t.txt", "t\n", "temp");
    run_network_action(&seed_root, &["push", "--", "origin", "refs/heads/temp-branch:refs/heads/temp-branch"]).unwrap();

    let clone_dir = base.path().join("clone");
    run_network_action(base.path().to_str().unwrap(), &["clone", "--", &bare_str, clone_dir.to_str().unwrap()]).unwrap();
    let clone_str = clone_dir.to_str().unwrap();
    assert!(load(clone_str).unwrap().remote_branches.iter().any(|b| b.contains("temp-branch")));

    run_network_action(&seed_root, &["push", "--delete", "--", "origin", "temp-branch"]).unwrap();
    run_network_action(clone_str, &["remote", "prune", "--", "origin"]).unwrap();
    assert!(!load(clone_str).unwrap().remote_branches.iter().any(|b| b.contains("temp-branch")));
}

#[test]
fn op_remote_web_urls_github_gitlab_bitbucket() {
    assert_eq!(
        commit_remote_url("git@github.com:org/repo.git", "abc").as_deref(),
        Some("https://github.com/org/repo/commit/abc")
    );
    assert_eq!(
        branch_remote_url("https://gitlab.example.com/org/repo.git", "refs/heads/main").as_deref(),
        Some("https://gitlab.example.com/org/repo/-/tree/main")
    );
    assert_eq!(
        tag_remote_url("https://bitbucket.org/org/repo.git", "refs/tags/v1.0").as_deref(),
        Some("https://bitbucket.org/org/repo/src/v1.0")
    );
}

// ============================================================================
// 2. Branches, Checkout & Upstreams
// ============================================================================

#[test]
fn op_branch_create_at_head_and_at_specific_commit() {
    let dir = tempfile::tempdir().unwrap();
    let root = init_repo(&dir);
    let c1 = commit_file(&root, "a.txt", "1\n", "c1");
    let c2 = commit_file(&root, "a.txt", "2\n", "c2");

    run(&root, &["switch", "-c", "at-head"]).unwrap();
    assert_eq!(head_sha(&root).as_deref(), Some(c2.as_str()));

    run(&root, &["switch", "-c", "at-c1", "--", &c1]).unwrap();
    assert_eq!(current_branch(&root).as_deref(), Some("at-c1"));
    assert_eq!(head_sha(&root).as_deref(), Some(c1.as_str()));
}

#[test]
fn op_branch_rename_updates_head_and_removes_old_ref() {
    let dir = tempfile::tempdir().unwrap();
    let root = init_repo(&dir);
    commit_file(&root, "a.txt", "1\n", "c1");
    run(&root, &["switch", "-c", "old-name"]).unwrap();
    run(&root, &["branch", "-m", "--", "old-name", "new-name"]).unwrap();
    assert_eq!(current_branch(&root).as_deref(), Some("new-name"));
    assert!(head_of_ref(&root, "refs/heads/old-name").is_none());
}

#[test]
fn op_branch_safe_delete_rejects_unmerged_force_delete_succeeds() {
    let dir = tempfile::tempdir().unwrap();
    let root = init_repo(&dir);
    commit_file(&root, "a.txt", "1\n", "c1");
    run(&root, &["switch", "-c", "unmerged"]).unwrap();
    commit_file(&root, "b.txt", "2\n", "unmerged commit");
    run(&root, &["switch", "--", "main"]).unwrap();

    assert!(run(&root, &["branch", "-d", "--", "unmerged"]).is_err());
    run(&root, &["branch", "-D", "--", "unmerged"]).unwrap();
    assert!(head_of_ref(&root, "refs/heads/unmerged").is_none());
}

#[test]
fn op_branch_detached_head_checkout_commit() {
    let dir = tempfile::tempdir().unwrap();
    let root = init_repo(&dir);
    let c1 = commit_file(&root, "a.txt", "1\n", "c1");
    commit_file(&root, "a.txt", "2\n", "c2");
    run(&root, &["switch", "--detach", "--", &c1]).unwrap();
    assert_eq!(current_branch(&root), None);
    assert_eq!(head_sha(&root).as_deref(), Some(c1.as_str()));
}

#[test]
fn op_branch_and_tag_same_name_disambiguation() {
    let dir = tempfile::tempdir().unwrap();
    let root = init_repo(&dir);
    let c1 = commit_file(&root, "init.txt", "init\n", "init");
    run(&root, &["switch", "-c", "release", "--", &c1]).unwrap();
    let br_sha = commit_file(&root, "br.txt", "br\n", "branch commit");
    run(&root, &["tag", "--", "release", &c1]).unwrap();

    assert_eq!(head_of_ref(&root, "refs/heads/release").as_deref(), Some(br_sha.as_str()));
    assert_eq!(head_of_ref(&root, "refs/tags/release").as_deref(), Some(c1.as_str()));

    run(&root, &["switch", "--detach", "--", "refs/tags/release"]).unwrap();
    assert_eq!(head_sha(&root).as_deref(), Some(c1.as_str()));
    run(&root, &["switch", "--", "release"]).unwrap();
    assert_eq!(head_sha(&root).as_deref(), Some(br_sha.as_str()));
}

#[test]
fn op_branch_nested_slashes_and_name_validation() {
    let dir = tempfile::tempdir().unwrap();
    let root = init_repo(&dir);
    commit_file(&root, "a.txt", "1\n", "c1");
    run(&root, &["switch", "-c", "feature/team/sub-task"]).unwrap();
    assert_eq!(current_branch(&root).as_deref(), Some("feature/team/sub-task"));

    assert!(is_valid_branch_name("feature/valid-1"));
    assert!(!is_valid_branch_name("-bad"));
    assert!(!is_valid_branch_name("bad..name"));
    assert!(!is_valid_branch_name(""));
}

#[test]
fn op_branch_commit_ids_and_exclusive_commit_ids() {
    let dir = tempfile::tempdir().unwrap();
    let root = init_repo(&dir);
    let c1 = commit_file(&root, "a.txt", "1\n", "c1");
    let c2 = commit_file(&root, "a.txt", "2\n", "c2");
    run(&root, &["switch", "-c", "side", "--", &c1]).unwrap();
    let c3 = commit_file(&root, "b.txt", "3\n", "c3");

    let main_ids = branch_commit_ids(&root, "main", 50).unwrap();
    assert!(main_ids.contains(&c1) && main_ids.contains(&c2) && !main_ids.contains(&c3));
    let excl = branch_exclusive_commit_ids(&root, "refs/heads/side", 50).unwrap();
    assert!(excl.contains(&c3) && !excl.contains(&c1));
}

#[test]
fn op_branch_upstream_set_and_unset() {
    let (_base, _bare, _seed, root) = seed_bare_remote();
    assert_eq!(branch_upstream(&root, "main"), Some(("origin".into(), "main".into())));
    run(&root, &["branch", "--unset-upstream", "--", "main"]).unwrap();
    assert_eq!(branch_upstream(&root, "main"), None);
}

#[test]
fn op_remote_branch_target_multi_slash_and_multi_remote() {
    let (base, origin_str, _seed, root) = seed_bare_remote();
    let up = base.path().join("upstream.git");
    std::fs::create_dir_all(&up).unwrap();
    let up_str = up.to_str().unwrap();
    run(up_str, &["init", "--bare", "-b", "main"]).unwrap();
    run(&root, &["remote", "add", "--", "upstream", up_str]).unwrap();
    run(&root, &["switch", "-c", "feature/deep/topic"]).unwrap();
    commit_file(&root, "t.txt", "t\n", "topic");
    run_network_action(
        &root,
        &["push", "--", "upstream", "refs/heads/feature/deep/topic:refs/heads/feature/deep/topic"],
    )
    .unwrap();
    run_network_action(&root, &["fetch", "--", "upstream"]).unwrap();
    assert_eq!(
        remote_branch_target(&root, "upstream/feature/deep/topic").unwrap(),
        ("upstream".into(), "refs/heads/feature/deep/topic".into())
    );
    assert_eq!(remote_url(&root, "origin"), origin_str);
}

#[test]
fn op_parse_track_counts_ahead_behind_variants() {
    assert_eq!(parse_track_counts("ahead 2, behind 5"), Some((2, 5)));
    assert_eq!(parse_track_counts("ahead 3"), Some((3, 0)));
    assert_eq!(parse_track_counts("behind 1"), Some((0, 1)));
    assert_eq!(parse_track_counts("gone"), None);
}

// ============================================================================
// 3. Staging, Unstaging, Committing & Working Tree
// ============================================================================

#[test]
fn op_unborn_stage_and_unstage_with_rm_cached() {
    let dir = tempfile::tempdir().unwrap();
    let root = init_repo(&dir);
    std::fs::write(dir.path().join("first.txt"), "hello\n").unwrap();
    run(&root, &["add", "--", "first.txt"]).unwrap();
    assert_eq!(load(&root).unwrap().files.iter().filter(|f| f.is_staged()).count(), 1);
    run(&root, &["rm", "--cached", "--", "first.txt"]).unwrap();
    assert_eq!(load(&root).unwrap().files.iter().filter(|f| f.is_staged()).count(), 0);
}

#[test]
fn op_stage_and_unstage_all_normal_and_unborn() {
    let dir = tempfile::tempdir().unwrap();
    let root = init_repo(&dir);
    std::fs::write(dir.path().join("a.txt"), "a\n").unwrap();
    std::fs::write(dir.path().join("b.txt"), "b\n").unwrap();
    run(&root, &["add", "-A"]).unwrap();
    assert_eq!(load(&root).unwrap().files.iter().filter(|f| f.is_staged()).count(), 2);
    run(&root, &["rm", "--cached", "-r", "--", "."]).unwrap();
    assert_eq!(load(&root).unwrap().files.iter().filter(|f| f.is_staged()).count(), 0);

    commit_file(&root, "a.txt", "a\n", "init");
    std::fs::write(dir.path().join("a.txt"), "a2\n").unwrap();
    run(&root, &["add", "-A"]).unwrap();
    assert!(load(&root).unwrap().files.iter().any(|f| f.path == "a.txt" && f.is_staged()));
    run(&root, &["reset", "--mixed", "HEAD"]).unwrap();
    assert!(!load(&root).unwrap().files.iter().any(|f| f.is_staged()));
}

#[test]
fn op_empty_directory_detection_and_gitkeep_staging() {
    let dir = tempfile::tempdir().unwrap();
    let root = init_repo(&dir);
    std::fs::create_dir_all(dir.path().join("empty_folder")).unwrap();
    assert!(is_empty_dir_path(&root, "empty_folder"));
    assert!(is_empty_dir_path(&root, "empty_folder/"));
    assert!(find_empty_untracked_dirs(&root, &[]).contains(&"empty_folder/".to_string()));

    let keep = ensure_gitkeep_in_empty_dir(&root, "empty_folder/").unwrap();
    assert_eq!(keep, "empty_folder/.gitkeep");
    run(&root, &["add", "--", &keep]).unwrap();
    assert!(load(&root).unwrap().files.iter().any(|f| f.path == "empty_folder/.gitkeep" && f.is_staged()));
}

#[test]
fn op_commit_with_signoff_and_no_verify() {
    let dir = tempfile::tempdir().unwrap();
    let root = init_repo(&dir);
    std::fs::write(dir.path().join("f.txt"), "1\n").unwrap();
    run(&root, &["add", "--", "f.txt"]).unwrap();
    run(&root, &["commit", "--signoff", "--no-verify", "-m", "signed commit"]).unwrap();
    let msg = run(&root, &["show", "-s", "--format=%B", "HEAD"]).unwrap();
    assert!(msg.contains("Signed-off-by: Test User <test@example.com>"));
}

#[test]
fn op_commit_amend_replaces_head_message_and_tree() {
    let dir = tempfile::tempdir().unwrap();
    let root = init_repo(&dir);
    commit_file(&root, "f.txt", "v1\n", "original");
    std::fs::write(dir.path().join("f.txt"), "v2\n").unwrap();
    run(&root, &["add", "--", "f.txt"]).unwrap();
    run(&root, &["commit", "--amend", "-m", "amended"]).unwrap();

    let repo = load(&root).unwrap();
    assert_eq!(repo.commits.len(), 1);
    assert_eq!(repo.commits[0].subject, "amended");
    assert_eq!(show_file_bytes(&root, "HEAD", "f.txt").unwrap(), b"v2\n");
}

#[test]
fn op_commit_template_strips_comments() {
    let dir = tempfile::tempdir().unwrap();
    let root = init_repo(&dir);
    let tmpl = dir.path().join(".gitmessage");
    std::fs::write(&tmpl, "# comment\nfeat: summary\n\nbody text\n").unwrap();
    run(&root, &["config", "commit.template", tmpl.to_str().unwrap()]).unwrap();
    let (sum, body) = read_commit_template(&root).unwrap();
    assert_eq!(sum, "feat: summary");
    assert_eq!(body, "body text");
}

#[test]
fn op_special_filenames_leading_dash_spaces_and_unicode() {
    let dir = tempfile::tempdir().unwrap();
    let root = init_repo(&dir);
    commit_file(&root, "-dash-file.txt", "dash\n", "dash");
    commit_file(&root, "docs/café notes.txt", "café\n", "unicode");
    assert_eq!(show_file_bytes(&root, "HEAD", "-dash-file.txt").unwrap(), b"dash\n");
    assert_eq!(show_file_bytes(&root, "HEAD", "docs/café notes.txt").unwrap(), "café\n".as_bytes());
    assert_eq!(object_size(&root, "HEAD", "-dash-file.txt"), Some(5));
}

#[test]
fn op_working_tree_editor_lf_crlf_and_binary_rejection() {
    let dir = tempfile::tempdir().unwrap();
    let root = init_repo(&dir);
    std::fs::write(dir.path().join("lf.txt"), "a\nb\n").unwrap();
    let (txt, eol) = read_working_tree_file(&root, "lf.txt").unwrap();
    assert_eq!(eol, "\n");
    save_working_tree_file(&root, "lf.txt", &format!("{txt}c\n"), eol).unwrap();
    assert_eq!(std::fs::read(dir.path().join("lf.txt")).unwrap(), b"a\nb\nc\n");

    std::fs::write(dir.path().join("bin.dat"), [0u8, 1, 2, 255]).unwrap();
    assert!(read_working_tree_file(&root, "bin.dat").is_err());
}

#[test]
fn op_discard_file_snapshot_succeeds_and_rejects_stale_edit() {
    let dir = tempfile::tempdir().unwrap();
    let root = init_repo(&dir);
    commit_file(&root, "f.txt", "clean\n", "base");
    std::fs::write(dir.path().join("f.txt"), "dirty1\n").unwrap();

    let stale = DiscardFileSnapshot::read(&root, "f.txt").unwrap();
    std::fs::write(dir.path().join("f.txt"), "dirty2\n").unwrap();
    assert!(stale.discard(&root, "f.txt", false).is_err());

    let fresh = DiscardFileSnapshot::read(&root, "f.txt").unwrap();
    fresh.discard(&root, "f.txt", false).unwrap();
    assert_eq!(std::fs::read_to_string(dir.path().join("f.txt")).unwrap(), "clean\n");
}

// ============================================================================
// 4. Merging & Conflict Resolution
// ============================================================================

#[test]
fn op_merge_fast_forward_only_succeeds_when_linear() {
    let dir = tempfile::tempdir().unwrap();
    let root = init_repo(&dir);
    commit_file(&root, "a.txt", "1\n", "base");
    run(&root, &["switch", "-c", "ff"]).unwrap();
    let tip = commit_file(&root, "b.txt", "2\n", "ff");
    run(&root, &["switch", "--", "main"]).unwrap();
    run(&root, &["merge", "--no-edit", "--ff-only", "--", "refs/heads/ff"]).unwrap();
    assert_eq!(head_sha(&root).as_deref(), Some(tip.as_str()));
}

#[test]
fn op_merge_fast_forward_only_fails_when_diverged() {
    let dir = tempfile::tempdir().unwrap();
    let root = init_repo(&dir);
    commit_file(&root, "a.txt", "1\n", "base");
    run(&root, &["switch", "-c", "side"]).unwrap();
    commit_file(&root, "side.txt", "s\n", "side");
    run(&root, &["switch", "--", "main"]).unwrap();
    commit_file(&root, "main.txt", "m\n", "main");
    assert!(run(&root, &["merge", "--no-edit", "--ff-only", "--", "refs/heads/side"]).is_err());
}

#[test]
fn op_merge_no_ff_creates_two_parent_merge_commit() {
    let dir = tempfile::tempdir().unwrap();
    let root = init_repo(&dir);
    commit_file(&root, "a.txt", "1\n", "base");
    run(&root, &["switch", "-c", "side"]).unwrap();
    commit_file(&root, "side.txt", "s\n", "side");
    run(&root, &["switch", "--", "main"]).unwrap();
    run(&root, &["merge", "--no-edit", "--no-ff", "--", "refs/heads/side"]).unwrap();
    assert_eq!(load(&root).unwrap().commits[0].parents.len(), 2);
}

#[test]
fn op_merge_squash_stages_without_merge_parent() {
    let dir = tempfile::tempdir().unwrap();
    let root = init_repo(&dir);
    commit_file(&root, "a.txt", "1\n", "base");
    run(&root, &["switch", "-c", "sq"]).unwrap();
    commit_file(&root, "sq.txt", "1\n", "sq1");
    commit_file(&root, "sq.txt", "2\n", "sq2");
    run(&root, &["switch", "--", "main"]).unwrap();

    run(&root, &["merge", "--no-edit", "--squash", "--", "refs/heads/sq"]).unwrap();
    assert!(load(&root).unwrap().files.iter().any(|f| f.path == "sq.txt" && f.is_staged()));
    run(&root, &["commit", "-m", "squashed"]).unwrap();
    assert_eq!(load(&root).unwrap().commits[0].parents.len(), 1);
}

#[test]
fn op_merge_conflict_abort_restores_clean_tree() {
    let dir = tempfile::tempdir().unwrap();
    let root = init_repo(&dir);
    commit_file(&root, "f.txt", "base\n", "base");
    run(&root, &["switch", "-c", "side"]).unwrap();
    commit_file(&root, "f.txt", "side\n", "side");
    run(&root, &["switch", "--", "main"]).unwrap();
    commit_file(&root, "f.txt", "main\n", "main");

    assert!(run(&root, &["merge", "--no-edit", "--", "refs/heads/side"]).is_err());
    assert_eq!(load(&root).unwrap().pending_operation, Some(PendingOperation::Merge));
    run_operation_control(&root, PendingOperation::Merge, "--abort").unwrap();
    assert_eq!(load(&root).unwrap().pending_operation, None);
    assert_eq!(std::fs::read_to_string(dir.path().join("f.txt")).unwrap(), "main\n");
}

#[test]
fn op_merge_conflict_resolve_side_ours_and_theirs() {
    let dir = tempfile::tempdir().unwrap();
    let root = init_repo(&dir);
    commit_file(&root, "a.txt", "base\n", "base");
    commit_file(&root, "b.txt", "base\n", "base2");
    run(&root, &["switch", "-c", "side"]).unwrap();
    commit_file(&root, "a.txt", "theirs-a\n", "side a");
    commit_file(&root, "b.txt", "theirs-b\n", "side b");
    run(&root, &["switch", "--", "main"]).unwrap();
    commit_file(&root, "a.txt", "ours-a\n", "main a");
    commit_file(&root, "b.txt", "ours-b\n", "main b");

    assert!(run(&root, &["merge", "--no-edit", "--", "refs/heads/side"]).is_err());
    resolve_conflict_side(&root, "a.txt", false).unwrap();
    resolve_conflict_side(&root, "b.txt", true).unwrap();
    assert_eq!(std::fs::read_to_string(dir.path().join("a.txt")).unwrap(), "ours-a\n");
    assert_eq!(std::fs::read_to_string(dir.path().join("b.txt")).unwrap(), "theirs-b\n");
    run(&root, &["commit", "--no-edit"]).unwrap();
    assert_eq!(load(&root).unwrap().pending_operation, None);
}

#[test]
fn op_merge_conflict_editor_hunk_choices_marker_guard_and_save() {
    let dir = tempfile::tempdir().unwrap();
    let root = init_repo(&dir);
    commit_file(&root, "f.txt", "top\nbase\nend\n", "base");
    run(&root, &["switch", "-c", "side"]).unwrap();
    commit_file(&root, "f.txt", "top\nside\nend\n", "side");
    run(&root, &["switch", "--", "main"]).unwrap();
    commit_file(&root, "f.txt", "top\nmain\nend\n", "main");
    assert!(run(&root, &["merge", "--no-edit", "--", "refs/heads/side"]).is_err());

    let mut edit = ConflictEdit::open(&root, "f.txt".into()).unwrap();
    assert!(edit.save(&root).is_err());
    edit.set_hunk_choice(0, HunkChoice::BothTheirsFirst);
    assert!(!edit.has_conflict_markers());
    edit.save(&root).unwrap();
    assert_eq!(std::fs::read_to_string(dir.path().join("f.txt")).unwrap(), "top\nside\nmain\nend\n");
}

#[test]
fn op_guard_staging_conflicts_blocks_conflicted_paths() {
    let dir = tempfile::tempdir().unwrap();
    let root = init_repo(&dir);
    commit_file(&root, "f.txt", "base\n", "base");
    run(&root, &["switch", "-c", "side"]).unwrap();
    commit_file(&root, "f.txt", "side\n", "side");
    run(&root, &["switch", "--", "main"]).unwrap();
    commit_file(&root, "f.txt", "main\n", "main");
    assert!(run(&root, &["merge", "--no-edit", "--", "refs/heads/side"]).is_err());

    assert!(guard_staging_conflicts(&root, &["f.txt"]).is_err());
    assert!(guard_staging_conflicts(&root, &["unrelated.txt"]).is_ok());
}

// ============================================================================
// 5. Rebase, Cherry-Pick, Revert, Drop & Reset
// ============================================================================

#[test]
fn op_reset_soft_keeps_changes_staged() {
    let dir = tempfile::tempdir().unwrap();
    let root = init_repo(&dir);
    let c1 = commit_file(&root, "a.txt", "1\n", "c1");
    commit_file(&root, "b.txt", "2\n", "c2");
    run(&root, &["reset", "--soft", "--end-of-options", &c1]).unwrap();
    assert_eq!(head_sha(&root).as_deref(), Some(c1.as_str()));
    assert!(load(&root).unwrap().files.iter().any(|f| f.path == "b.txt" && f.is_staged()));
}

#[test]
fn op_reset_mixed_keeps_changes_unstaged() {
    let dir = tempfile::tempdir().unwrap();
    let root = init_repo(&dir);
    let c1 = commit_file(&root, "a.txt", "1\n", "c1");
    commit_file(&root, "b.txt", "2\n", "c2");
    run(&root, &["reset", "--mixed", "--end-of-options", &c1]).unwrap();
    assert!(load(&root).unwrap().files.iter().any(|f| f.path == "b.txt" && f.is_unstaged()));
    assert!(!load(&root).unwrap().files.iter().any(|f| f.is_staged()));
}

#[test]
fn op_reset_hard_discards_tracked_changes() {
    let dir = tempfile::tempdir().unwrap();
    let root = init_repo(&dir);
    let c1 = commit_file(&root, "a.txt", "1\n", "c1");
    std::fs::write(dir.path().join("a.txt"), "dirty\n").unwrap();
    run(&root, &["reset", "--hard", "--end-of-options", &c1]).unwrap();
    assert_eq!(std::fs::read_to_string(dir.path().join("a.txt")).unwrap(), "1\n");
}

#[test]
fn op_guard_reset_obstructions_blocks_untracked_overwrite() {
    let dir = tempfile::tempdir().unwrap();
    let root = init_repo(&dir);
    let c1 = commit_file(&root, "a.txt", "1\n", "c1");
    let c2 = commit_file(&root, "b.txt", "2\n", "c2");
    run(&root, &["reset", "--hard", &c1]).unwrap();
    std::fs::write(dir.path().join("b.txt"), "untracked\n").unwrap();
    assert!(guard_reset_obstructions(&root, &c2, false).is_err());
}

#[test]
fn op_cherry_pick_normal_and_no_commit() {
    let dir = tempfile::tempdir().unwrap();
    let root = init_repo(&dir);
    let c1 = commit_file(&root, "a.txt", "1\n", "c1");
    let c2 = commit_file(&root, "b.txt", "2\n", "c2");

    run(&root, &["switch", "-c", "side", "--", &c1]).unwrap();
    run(&root, &["cherry-pick", "--no-commit", "--end-of-options", &c2]).unwrap();
    assert!(load(&root).unwrap().files.iter().any(|f| f.path == "b.txt" && f.is_staged()));
    run(&root, &["reset", "--hard", "HEAD"]).unwrap();

    run(&root, &["cherry-pick", "--end-of-options", &c2]).unwrap();
    assert_eq!(load(&root).unwrap().commits[0].subject, "c2");
}

#[test]
fn op_cherry_pick_conflict_resolve_and_continue() {
    let dir = tempfile::tempdir().unwrap();
    let root = init_repo(&dir);
    commit_file(&root, "f.txt", "base\n", "base");
    run(&root, &["switch", "-c", "side"]).unwrap();
    let side_c = commit_file(&root, "f.txt", "side\n", "side change");
    run(&root, &["switch", "--", "main"]).unwrap();
    commit_file(&root, "f.txt", "main\n", "main change");

    assert!(run(&root, &["cherry-pick", "--end-of-options", &side_c]).is_err());
    assert_eq!(load(&root).unwrap().pending_operation, Some(PendingOperation::CherryPick));
    let mut edit = ConflictEdit::open(&root, "f.txt".into()).unwrap();
    edit.set_hunk_choice(0, HunkChoice::BothOursFirst);
    edit.save(&root).unwrap();
    run(&root, &["add", "--", "f.txt"]).unwrap();
    run_operation_control(&root, PendingOperation::CherryPick, "--continue").unwrap();
    assert_eq!(load(&root).unwrap().pending_operation, None);
    assert!(std::fs::read_to_string(dir.path().join("f.txt")).unwrap().contains("main\nside"));
}

#[test]
fn op_revert_normal_and_no_commit() {
    let dir = tempfile::tempdir().unwrap();
    let root = init_repo(&dir);
    commit_file(&root, "a.txt", "1\n", "c1");
    let c2 = commit_file(&root, "b.txt", "2\n", "c2");

    run(&root, &["revert", "--no-commit", "--end-of-options", &c2]).unwrap();
    assert!(load(&root).unwrap().files.iter().any(|f| f.path == "b.txt" && f.is_staged()));
    run(&root, &["reset", "--hard", "HEAD"]).unwrap();

    run(&root, &["revert", "--no-edit", "--end-of-options", &c2]).unwrap();
    assert!(!dir.path().join("b.txt").exists());
}

#[test]
fn op_revert_merge_commit_with_mainline_parent() {
    let dir = tempfile::tempdir().unwrap();
    let root = init_repo(&dir);
    commit_file(&root, "a.txt", "1\n", "base");
    run(&root, &["switch", "-c", "side"]).unwrap();
    commit_file(&root, "side.txt", "s\n", "side");
    run(&root, &["switch", "--", "main"]).unwrap();
    run(&root, &["merge", "--no-ff", "--no-edit", "--", "refs/heads/side"]).unwrap();
    let merge_sha = head_sha(&root).unwrap();
    assert!(dir.path().join("side.txt").exists());

    run(&root, &["revert", "-m", "1", "--no-edit", "--end-of-options", &merge_sha]).unwrap();
    assert!(!dir.path().join("side.txt").exists());
}

#[test]
fn op_drop_commit_removes_middle_commit_and_guards_invalid_targets() {
    let dir = tempfile::tempdir().unwrap();
    let root = init_repo(&dir);
    commit_file(&root, "a.txt", "1\n", "c1");
    let c2 = commit_file(&root, "b.txt", "2\n", "c2");
    commit_file(&root, "c.txt", "3\n", "c3");

    assert!(guard_drop_commit(&root, "not-a-sha").is_err());
    guard_drop_commit(&root, &c2).unwrap();
    let parent = format!("{c2}^");
    run(
        &root,
        &[
            "-c",
            "core.editor=true",
            "rebase",
            "--no-update-refs",
            "--no-autostash",
            "--no-rebase-merges",
            "--reapply-cherry-picks",
            "--empty=keep",
            "--onto",
            &parent,
            "--",
            &c2,
        ],
    )
    .unwrap();
    let log_out = run(&root, &["log", "--format=%s", "HEAD"]).unwrap();
    assert_eq!(log_out.lines().collect::<Vec<_>>(), vec!["c3", "c1"]);
}

#[test]
fn op_rebase_conflict_skip_and_abort() {
    let dir = tempfile::tempdir().unwrap();
    let root = init_repo(&dir);
    commit_file(&root, "f.txt", "base\n", "base");
    run(&root, &["switch", "-c", "side"]).unwrap();
    commit_file(&root, "f.txt", "side\n", "side conflict");
    commit_file(&root, "extra.txt", "extra\n", "side extra");
    run(&root, &["switch", "--", "main"]).unwrap();
    commit_file(&root, "f.txt", "main\n", "main edit");

    // Rebase conflict -> abort
    run(&root, &["switch", "--", "side"]).unwrap();
    assert!(run(&root, &["rebase", "--no-update-refs", "--no-autostash", "--", "refs/heads/main"]).is_err());
    assert_eq!(load(&root).unwrap().pending_operation, Some(PendingOperation::Rebase));
    run_operation_control(&root, PendingOperation::Rebase, "--abort").unwrap();
    assert_eq!(load(&root).unwrap().pending_operation, None);

    // Rebase conflict -> skip applies remaining commit
    assert!(run(&root, &["rebase", "--no-update-refs", "--no-autostash", "--", "refs/heads/main"]).is_err());
    run_operation_control(&root, PendingOperation::Rebase, "--skip").unwrap();
    assert_eq!(load(&root).unwrap().pending_operation, None);
    assert!(dir.path().join("extra.txt").exists());
}

#[test]
fn op_interactive_rebase_all_five_actions_in_one_plan() {
    let dir = tempfile::tempdir().unwrap();
    let root = init_repo(&dir);
    let base = commit_file(&root, "doc.txt", "0\n", "base");
    let c1 = commit_file(&root, "doc.txt", "0\n1\n", "c1");
    let c2 = commit_file(&root, "doc.txt", "0\n1\n2\n", "c2");
    let c3 = commit_file(&root, "doc.txt", "0\n1\n2\n3\n", "c3");
    let c4 = commit_file(&root, "drop.txt", "drop\n", "c4 drop");
    let c5 = commit_file(&root, "keep.txt", "keep\n", "c5 reword");

    let todo = vec![
        format!("pick {c1} c1"),
        format!("fixup {c2} c2"),
        format!("squash {c3} c3"),
        format!("drop {c4} c4 drop"),
        format!("reword {c5} c5 reword"),
    ];
    run_interactive_rebase(&root, &base, &todo, &["final reworded c5".into()]).unwrap();
    assert!(!dir.path().join("drop.txt").exists());
    assert!(dir.path().join("keep.txt").exists());
    let log_out = run(&root, &["log", "--format=%s", &format!("{base}..HEAD")]).unwrap();
    assert_eq!(log_out.lines().collect::<Vec<_>>(), vec!["final reworded c5", "c1"]);
}

#[test]
fn op_interactive_rebase_rejects_invalid_plan_and_empty_reword() {
    let dir = tempfile::tempdir().unwrap();
    let root = init_repo(&dir);
    let base = commit_file(&root, "doc.txt", "0\n", "base");
    let c1 = commit_file(&root, "doc.txt", "1\n", "c1");

    assert!(run_interactive_rebase(&root, &base, &[format!("bogus {c1}")], &[]).is_err());
    assert!(run_interactive_rebase(&root, &base, &[format!("reword {c1}")], &[]).is_err());
    assert!(run_interactive_rebase(&root, &base, &[format!("reword {c1}")], &["   ".into()]).is_err());
}

// ============================================================================
// 6. Fetch, Pull, Push, Force Push & Tags
// ============================================================================

#[test]
fn op_fetch_all_and_pull_ff_only() {
    let (base, bare_str, _seed, seed_root) = seed_bare_remote();
    let b_path = base.path().join("b");
    run_network_action(base.path().to_str().unwrap(), &["clone", "--", &bare_str, b_path.to_str().unwrap()]).unwrap();
    let b = b_path.to_str().unwrap();

    let next_sha = commit_file(&seed_root, "n.txt", "n\n", "next");
    run_network_action(&seed_root, &["push", "--", "origin", "refs/heads/main:refs/heads/main"]).unwrap();
    run_network_action(b, &["fetch", "--all", "--prune"]).unwrap();
    run_network_action(b, &["pull", "--ff-only"]).unwrap();
    assert_eq!(head_sha(b).as_deref(), Some(next_sha.as_str()));
}

#[test]
fn op_pull_rebase_and_pull_merge_on_diverged_branch() {
    let (base, bare_str, _seed, seed_root) = seed_bare_remote();
    let b_path = base.path().join("b");
    run_network_action(base.path().to_str().unwrap(), &["clone", "--", &bare_str, b_path.to_str().unwrap()]).unwrap();
    let b = b_path.to_str().unwrap();
    run(b, &["config", "user.name", "B"]).unwrap();
    run(b, &["config", "user.email", "b@example.com"]).unwrap();

    commit_file(&seed_root, "s.txt", "s\n", "remote edit");
    run_network_action(&seed_root, &["push", "--", "origin", "refs/heads/main:refs/heads/main"]).unwrap();
    commit_file(b, "l.txt", "l\n", "local edit");

    run_network_action(b, &["pull", "--rebase"]).unwrap();
    assert_eq!(load(b).unwrap().commits[0].parents.len(), 1);
    run_network_action(b, &["push", "--", "origin", "refs/heads/main:refs/heads/main"]).unwrap();

    // Now test pull --no-rebase (merge)
    run_network_action(&seed_root, &["pull", "--ff-only"]).unwrap();
    commit_file(&seed_root, "s2.txt", "s2\n", "remote edit 2");
    run_network_action(&seed_root, &["push", "--", "origin", "refs/heads/main:refs/heads/main"]).unwrap();
    commit_file(b, "l2.txt", "l2\n", "local edit 2");
    run_network_action(b, &["pull", "--no-rebase"]).unwrap();
    assert_eq!(load(b).unwrap().commits[0].parents.len(), 2);
}

#[test]
fn op_push_non_current_branch_without_checkout() {
    let (_base, _bare_str, _seed, root) = seed_bare_remote();
    run(&root, &["switch", "-c", "bg-branch"]).unwrap();
    let tip = commit_file(&root, "bg.txt", "bg\n", "bg commit");
    run(&root, &["switch", "--", "main"]).unwrap();

    run_network_action(
        &root,
        &["push", "--set-upstream", "--", "origin", "refs/heads/bg-branch:refs/heads/bg-branch"],
    )
    .unwrap();
    assert_eq!(current_branch(&root).as_deref(), Some("main"));
    assert_eq!(head_of_ref(&root, "refs/remotes/origin/bg-branch").as_deref(), Some(tip.as_str()));
}

#[test]
fn op_push_rejected_non_fast_forward_and_stale_lease_cannot_force_overwrite() {
    let (base, bare_str, _seed, seed_root) = seed_bare_remote();
    let b_path = base.path().join("b");
    run_network_action(base.path().to_str().unwrap(), &["clone", "--", &bare_str, b_path.to_str().unwrap()]).unwrap();
    let b = b_path.to_str().unwrap();
    run(b, &["config", "user.name", "B"]).unwrap();
    run(b, &["config", "user.email", "b@example.com"]).unwrap();

    commit_file(b, "b.txt", "b\n", "b push");
    run_network_action(b, &["push", "--", "origin", "refs/heads/main:refs/heads/main"]).unwrap();

    commit_file(&seed_root, "a.txt", "a\n", "a local");
    assert!(run_network_action(&seed_root, &["push", "--", "origin", "refs/heads/main:refs/heads/main"]).is_err());
    assert!(
        run_network_action(
            &seed_root,
            &["push", "--force-with-lease", "--force-if-includes", "--", "origin", "refs/heads/main:refs/heads/main"],
        )
        .is_err()
    );
    for flags in [
        vec!["push", "--force", "--", "origin", "refs/heads/main:refs/heads/main"],
        vec!["push", "--", "origin", "+refs/heads/main:refs/heads/main"],
    ] {
        assert!(run_network_action(&seed_root, &flags).unwrap_err().contains("blocked"));
    }
    assert_eq!(head_sha(&bare_str), head_sha(b));
}

#[test]
fn op_push_force_with_lease_succeeds_when_remote_matches() {
    let (_base, _bare_str, _seed, root) = seed_bare_remote();
    run(&root, &["commit", "--amend", "-m", "rewritten tip"]).unwrap();
    let new_tip = head_sha(&root).unwrap();
    run_network_action(
        &root,
        &[
            "push",
            "--force-with-lease",
            "--force-if-includes",
            "--set-upstream",
            "--",
            "origin",
            "refs/heads/main:refs/heads/main",
        ],
    )
    .unwrap();
    assert_eq!(head_of_ref(&root, "refs/remotes/origin/main").as_deref(), Some(new_tip.as_str()));
}

#[test]
fn op_tags_lightweight_annotated_checkout_and_delete() {
    let dir = tempfile::tempdir().unwrap();
    let root = init_repo(&dir);
    let c1 = commit_file(&root, "a.txt", "1\n", "c1");
    commit_file(&root, "a.txt", "2\n", "c2");

    run(&root, &["tag", "--", "v1.0", &c1]).unwrap();
    run(&root, &["tag", "-a", "-m", "Release 2.0", "--", "v2.0"]).unwrap();
    assert_eq!(head_of_ref(&root, "refs/tags/v1.0").as_deref(), Some(c1.as_str()));

    run(&root, &["switch", "--detach", "--", "refs/tags/v1.0"]).unwrap();
    assert_eq!(head_sha(&root).as_deref(), Some(c1.as_str()));
    run(&root, &["tag", "-d", "--", "v1.0"]).unwrap();
    assert!(head_of_ref(&root, "refs/tags/v1.0").is_none());
}

#[test]
fn op_tags_push_single_push_all_and_delete_remote_with_lease() {
    let (_base, bare_str, _seed, root) = seed_bare_remote();
    run(&root, &["tag", "--", "v1.0"]).unwrap();
    run(&root, &["tag", "-a", "-m", "v2", "--", "v2.0"]).unwrap();
    run_network_action(&root, &["push", "--", "origin", "refs/tags/v1.0"]).unwrap();
    run_network_action(&root, &["push", "--tags", "--", "origin"]).unwrap();

    let tip = head_of_ref(&root, "refs/tags/v1.0").unwrap();
    let lease = format!("--force-with-lease=refs/tags/v1.0:{tip}");
    run_network_action(&root, &["push", &lease, "--delete", "--", "origin", "refs/tags/v1.0"]).unwrap();
    assert!(head_of_ref(&bare_str, "refs/tags/v1.0").is_none());
    assert!(head_of_ref(&bare_str, "refs/tags/v2.0").is_some());
}

#[test]
fn op_guard_undo_redo_detects_head_and_branch_drift() {
    let dir = tempfile::tempdir().unwrap();
    let root = init_repo(&dir);
    let c1 = commit_file(&root, "a.txt", "1\n", "c1");
    let c2 = commit_file(&root, "a.txt", "2\n", "c2");
    assert!(guard_undo_redo(&root, &c2, "main").is_ok());
    assert!(guard_undo_redo(&root, &c1, "main").is_err());
    assert!(guard_undo_redo(&root, &c2, "other").is_err());
}

// ============================================================================
// 7. Stashes
// ============================================================================

#[test]
fn op_stash_push_staged_only_leaves_unstaged_intact() {
    let dir = tempfile::tempdir().unwrap();
    let root = init_repo(&dir);
    commit_file(&root, "app.txt", "base\n", "base");
    std::fs::write(dir.path().join("app.txt"), "staged\n").unwrap();
    run(&root, &["add", "--", "app.txt"]).unwrap();
    std::fs::write(dir.path().join("unstaged.txt"), "keep\n").unwrap();

    run(&root, &["stash", "push", "--staged", "-m", "only staged"]).unwrap();
    assert!(dir.path().join("unstaged.txt").exists());
    assert_eq!(std::fs::read_to_string(dir.path().join("app.txt")).unwrap(), "base\n");
    assert_eq!(load(&root).unwrap().stashes.len(), 1);
}

#[test]
fn op_stash_push_include_untracked_and_pop() {
    let dir = tempfile::tempdir().unwrap();
    let root = init_repo(&dir);
    commit_file(&root, "app.txt", "base\n", "base");
    std::fs::write(dir.path().join("new.txt"), "hello\n").unwrap();

    run(&root, &["stash", "push", "--include-untracked", "-m", "with untracked"]).unwrap();
    assert!(!dir.path().join("new.txt").exists());
    run(&root, &["stash", "pop", "stash@{0}"]).unwrap();
    assert_eq!(std::fs::read_to_string(dir.path().join("new.txt")).unwrap(), "hello\n");
    assert!(load(&root).unwrap().stashes.is_empty());
}

#[test]
fn op_stash_apply_with_index_restores_staged_and_unstaged_separately() {
    let dir = tempfile::tempdir().unwrap();
    let root = init_repo(&dir);
    commit_file(&root, "s.txt", "a\nb\nc\n", "base");
    std::fs::write(dir.path().join("s.txt"), "A\nb\nc\n").unwrap();
    run(&root, &["add", "--", "s.txt"]).unwrap();
    std::fs::write(dir.path().join("s.txt"), "A\nb\nC\n").unwrap();
    run(&root, &["stash", "push", "-m", "staged+unstaged"]).unwrap();

    run(&root, &["stash", "apply", "--index", "stash@{0}"]).unwrap();
    assert_eq!(show_file_bytes(&root, ":0", "s.txt").unwrap(), b"A\nb\nc\n");
    assert_eq!(std::fs::read_to_string(dir.path().join("s.txt")).unwrap(), "A\nb\nC\n");
}

#[test]
fn op_stash_branch_creates_branch_and_drops_stash() {
    let dir = tempfile::tempdir().unwrap();
    let root = init_repo(&dir);
    commit_file(&root, "a.txt", "base\n", "base");
    std::fs::write(dir.path().join("a.txt"), "stashed\n").unwrap();
    run(&root, &["stash", "push", "-m", "for branch"]).unwrap();

    run(&root, &["stash", "branch", "from-stash", "stash@{0}"]).unwrap();
    assert_eq!(current_branch(&root).as_deref(), Some("from-stash"));
    assert!(load(&root).unwrap().stashes.is_empty());
    assert_eq!(std::fs::read_to_string(dir.path().join("a.txt")).unwrap(), "stashed\n");
}

#[test]
fn op_stash_drop_and_clear() {
    let dir = tempfile::tempdir().unwrap();
    let root = init_repo(&dir);
    commit_file(&root, "a.txt", "base\n", "base");
    for msg in ["s1", "s2", "s3"] {
        std::fs::write(dir.path().join("a.txt"), format!("{msg}\n")).unwrap();
        run(&root, &["stash", "push", "-m", msg]).unwrap();
    }
    assert_eq!(load(&root).unwrap().stashes.len(), 3);
    run(&root, &["stash", "drop", "stash@{0}"]).unwrap();
    assert_eq!(load(&root).unwrap().stashes.len(), 2);
    run(&root, &["stash", "clear"]).unwrap();
    assert!(load(&root).unwrap().stashes.is_empty());
}

#[test]
fn op_stash_pop_conflict_preserves_stash_entry() {
    let dir = tempfile::tempdir().unwrap();
    let root = init_repo(&dir);
    commit_file(&root, "s.txt", "base\n", "base");
    std::fs::write(dir.path().join("s.txt"), "stashed\n").unwrap();
    run(&root, &["stash", "push", "-m", "conflict stash"]).unwrap();
    commit_file(&root, "s.txt", "main-change\n", "diverge");

    assert!(run(&root, &["stash", "pop", "stash@{0}"]).is_err());
    assert_eq!(load(&root).unwrap().stashes.len(), 1);
}

#[test]
fn op_stash_amend_message_with_gpg_sign_enabled_and_snapshot_guard() {
    let dir = tempfile::tempdir().unwrap();
    let root = init_repo(&dir);
    commit_file(&root, "a.txt", "base\n", "base");
    std::fs::write(dir.path().join("a.txt"), "edit\n").unwrap();
    run(&root, &["stash", "push", "-m", "old msg"]).unwrap();

    let snap = load(&root).unwrap().stash_ids;
    assert!(guard_stash_snapshot(&root, &snap).is_ok());

    run(&root, &["config", "commit.gpgSign", "true"]).unwrap();
    run(&root, &["config", "gpg.program", "/nonexistent/gpg"]).unwrap();
    amend_stash_message(&root, "stash@{0}", "new msg").unwrap();
    assert!(load(&root).unwrap().stashes[0].contains("new msg"));
    assert!(guard_stash_snapshot(&root, &snap).is_err());
    assert!(amend_stash_message(&root, "stash@{99}", "nope").is_err());
    assert!(amend_stash_message(&root, "stash@{0}", "  ").is_err());
}

// ============================================================================
// 8. Hunk/Line Patching, Worktrees, Submodules, Bisect, Inspection & Hooks
// ============================================================================

#[test]
fn op_hunk_stage_unstage_and_discard_with_no_trailing_newline() {
    let dir = tempfile::tempdir().unwrap();
    let root = init_repo(&dir);
    commit_file(
        &root,
        "noeol.txt",
        "line1\nline2\nline3\nline4\nline5\nline6\nline7\nline8\nline9\nline10\nline11\nline12",
        "base",
    );
    std::fs::write(
        dir.path().join("noeol.txt"),
        "LINE1\nline2\nline3\nline4\nline5\nline6\nline7\nline8\nline9\nline10\nline11\nLINE12",
    )
    .unwrap();

    let diff = run(&root, &["diff", "--", "noeol.txt"]).unwrap();
    apply_hunk(&root, &diff, 0, false).unwrap();
    let staged = show_file_bytes(&root, ":0", "noeol.txt").unwrap();
    assert!(staged.starts_with(b"LINE1\n") && staged.ends_with(b"line12"));

    let rem = run(&root, &["diff", "--", "noeol.txt"]).unwrap();
    discard_hunk(&root, &rem, 0).unwrap();
    assert!(std::fs::read_to_string(dir.path().join("noeol.txt")).unwrap().ends_with("line12"));

    let cached = run(&root, &["diff", "--cached", "--", "noeol.txt"]).unwrap();
    apply_hunk(&root, &cached, 0, true).unwrap();
    assert!(run(&root, &["diff", "--cached", "--", "noeol.txt"]).unwrap().trim().is_empty());
}

#[test]
fn op_line_stage_unstage_and_discard_single_and_multi_line() {
    let dir = tempfile::tempdir().unwrap();
    let root = init_repo(&dir);
    commit_file(&root, "lines.txt", "a\nb\nc\n", "base");
    std::fs::write(dir.path().join("lines.txt"), "a\nB1\nB2\nc\n").unwrap();

    let diff = run(&root, &["diff", "--", "lines.txt"]).unwrap();
    let added: Vec<usize> = diff
        .lines()
        .enumerate()
        .filter_map(|(i, l)| (l == "+B1" || l == "+B2").then_some(i))
        .collect();
    assert_eq!(added.len(), 2);

    stage_line(&root, &diff, added[0]).unwrap();
    assert!(String::from_utf8(show_file_bytes(&root, ":0", "lines.txt").unwrap()).unwrap().contains("B1"));

    let cached = run(&root, &["diff", "--cached", "--", "lines.txt"]).unwrap();
    let b1_idx = cached.lines().position(|l| l == "+B1").unwrap();
    unstage_line(&root, &cached, b1_idx).unwrap();
    assert!(run(&root, &["diff", "--cached", "--", "lines.txt"]).unwrap().trim().is_empty());

    let diff2 = run(&root, &["diff", "--", "lines.txt"]).unwrap();
    let both: Vec<usize> = diff2
        .lines()
        .enumerate()
        .filter_map(|(i, l)| (l == "+B1" || l == "+B2").then_some(i))
        .collect();
    discard_lines(&root, &diff2, &both).unwrap();
    assert!(!std::fs::read_to_string(dir.path().join("lines.txt")).unwrap().contains("B1"));
}

#[test]
fn op_discard_all_changes_normal_and_unborn_repo() {
    let unborn_dir = tempfile::tempdir().unwrap();
    let unborn_root = init_repo(&unborn_dir);
    std::fs::write(unborn_dir.path().join("u.txt"), "u\n").unwrap();
    run(&unborn_root, &["add", "--", "u.txt"]).unwrap();
    discard_all_changes(&unborn_root).unwrap();
    assert!(!unborn_dir.path().join("u.txt").exists());
    assert!(load(&unborn_root).unwrap().files.is_empty());

    let normal_dir = tempfile::tempdir().unwrap();
    let normal_root = init_repo(&normal_dir);
    commit_file(&normal_root, "k.txt", "clean\n", "base");
    std::fs::write(normal_dir.path().join("k.txt"), "dirty\n").unwrap();
    std::fs::write(normal_dir.path().join("extra.txt"), "untracked\n").unwrap();
    discard_all_changes(&normal_root).unwrap();
    assert_eq!(std::fs::read_to_string(normal_dir.path().join("k.txt")).unwrap(), "clean\n");
    assert!(!normal_dir.path().join("extra.txt").exists());
}

#[test]
fn op_worktree_add_list_and_remove() {
    let base = tempfile::tempdir().unwrap();
    let dir = tempfile::tempdir().unwrap();
    let root = init_repo(&dir);
    let c1 = commit_file(&root, "a.txt", "1\n", "c1");
    let wt = base.path().join("wt-1");
    run(&root, &["worktree", "add", "--", wt.to_str().unwrap(), &c1]).unwrap();
    assert!(load(&root).unwrap().worktrees.len() >= 2);
    run(&root, &["worktree", "remove", "--", wt.to_str().unwrap()]).unwrap();
    assert_eq!(load(&root).unwrap().worktrees.len(), 1);
}

#[test]
fn op_submodule_add_sync_and_update() {
    let dir = tempfile::tempdir().unwrap();
    let root = init_repo(&dir);
    commit_file(&root, "a.txt", "1\n", "c1");

    let sub_dir = tempfile::tempdir().unwrap();
    let sub_root = init_repo(&sub_dir);
    commit_file(&sub_root, "sub.txt", "sub\n", "sub init");

    run(&root, &["-c", "protocol.file.allow=always", "submodule", "add", "--", &sub_root, "deps/sub"]).unwrap();
    run(&root, &["commit", "-m", "add sub"]).unwrap();
    run(&root, &["submodule", "sync", "--recursive", "--", "deps/sub"]).unwrap();
    run(
        &root,
        &["-c", "protocol.file.allow=always", "submodule", "update", "--init", "--recursive", "--", "deps/sub"],
    )
    .unwrap();
    assert!(load(&root).unwrap().submodules.iter().any(|s| s.contains("deps/sub")));
}

#[test]
fn op_bisect_start_bad_good_reset_and_history_guard() {
    let dir = tempfile::tempdir().unwrap();
    let root = init_repo(&dir);
    let c1 = commit_file(&root, "a.txt", "1\n", "good");
    commit_file(&root, "a.txt", "2\n", "mid");
    let c3 = commit_file(&root, "a.txt", "3\n", "bad");

    run(&root, &["bisect", "start"]).unwrap();
    assert!(guard_history_operation(&root).is_err());
    run(&root, &["bisect", "bad", &c3]).unwrap();
    run(&root, &["bisect", "good", &c1]).unwrap();
    run(&root, &["bisect", "reset"]).unwrap();
    assert!(guard_history_operation(&root).is_ok());
}

#[test]
fn op_rename_following_file_history_and_compare_revisions() {
    let dir = tempfile::tempdir().unwrap();
    let root = init_repo(&dir);
    let c1 = commit_file(&root, "old.txt", "hello\n", "c1");
    run(&root, &["mv", "old.txt", "new.txt"]).unwrap();
    std::fs::write(dir.path().join("new.txt"), "hello\nworld\n").unwrap();
    run(&root, &["add", "--", "new.txt"]).unwrap();
    run(&root, &["commit", "-m", "rename"]).unwrap();
    let c2 = head_sha(&root).unwrap();

    assert_eq!(file_history_entries(&root, &c2, "new.txt").unwrap().len(), 2);
    assert!(compare_revisions(&root, &c1, &c2).unwrap().contains("new.txt"));
}

#[test]
fn op_export_archive_zip_commit_patch_blame_reflog_grep_and_contributors() {
    let base = tempfile::tempdir().unwrap();
    let dir = tempfile::tempdir().unwrap();
    let root = init_repo(&dir);
    let c1 = commit_file(&root, "app.rs", "fn main() { println!(\"needle\"); }\n", "init");

    let zip_dest = base.path().join("snap.zip");
    export_commit_archive(&root, &c1, zip_dest.to_str().unwrap()).unwrap();
    assert!(std::fs::metadata(&zip_dest).unwrap().len() > 0);
    assert!(!commit_patch(&root, &c1).unwrap().is_empty());
    assert!(!file_history(&root, &c1, "app.rs").unwrap().is_empty());
    assert!(!file_blame(&root, &c1, "app.rs").unwrap().is_empty());
    assert!(!reflog(&root).unwrap().is_empty());
    assert!(!grep_files(&root, "needle").unwrap().is_empty());
    assert!(!contributors(&root).unwrap().is_empty());
}

#[test]
fn op_history_pagination_coauthors_repo_root_and_metadata() {
    let dir = tempfile::tempdir().unwrap();
    let root = init_repo(&dir);
    commit_file(&root, "1.txt", "1\n", "c1");
    commit_file(&root, "2.txt", "2\n", "c2");
    commit_file(&root, "3.txt", "3\n", "c3");

    let (commits, has_more) = history(&root, 2).unwrap();
    assert_eq!(commits.len(), 2);
    assert!(has_more);
    assert_eq!(
        parse_coauthors("body\n\nCo-authored-by: Alice <alice@example.com>"),
        vec!["Alice".to_string()]
    );
    let sub = dir.path().join("sub");
    std::fs::create_dir_all(&sub).unwrap();
    assert!(is_own_git_repo_root(&root));
    assert!(!is_own_git_repo_root(sub.to_str().unwrap()));
    assert!(!git_version().is_empty());
    assert!(git_dirs(&root).is_some());
    assert_eq!(repo_summary(&root).branch, "main");
    assert!(repo_fingerprint(&root, Some("1.txt")).is_some());
}

#[test]
fn op_hooks_detection_tilde_path_and_gitignore_dedup() {
    let dir = tempfile::tempdir().unwrap();
    let root = init_repo(&dir);
    commit_file(&root, "a.txt", "1\n", "init");

    append_gitignore(&root, "*.log").unwrap();
    append_gitignore(&root, "*.log").unwrap();
    let gi = std::fs::read_to_string(dir.path().join(".gitignore")).unwrap();
    assert_eq!(gi.matches("*.log").count(), 1);

    if let Some(home) = crate::platform::home_dir() {
        let rel_dir = ".gitscylla_test_hooks_dir_tmp2";
        let full_dir = home.join(rel_dir);
        if std::fs::create_dir_all(&full_dir).is_ok() {
            let hook_file = full_dir.join("pre-commit");
            let _ = std::fs::write(&hook_file, "#!/bin/sh\nexit 0\n");
            #[cfg(unix)]
            {
                use std::os::unix::fs::PermissionsExt;
                let _ = std::fs::set_permissions(&hook_file, std::fs::Permissions::from_mode(0o755));
            }
            run(&root, &["config", "core.hooksPath", &format!("~/{rel_dir}")]).unwrap();
            let warn = detect_missing_git_hooks(&root);
            let _ = std::fs::remove_dir_all(&full_dir);
            assert!(warn.is_none());
        }
    }
}

// ============================================================================
// 9. Extended Real-World Git Edge Cases
// ============================================================================

#[test]
fn edge_orphan_branch_and_unrelated_histories_merge() {
    let dir = tempfile::tempdir().unwrap();
    let root = init_repo(&dir);
    commit_file(&root, "main.txt", "main\n", "main init");

    run(&root, &["switch", "--orphan", "docs"]).unwrap();
    commit_file(&root, "doc.md", "# Docs\n", "orphan docs init");
    assert_eq!(current_branch(&root).as_deref(), Some("docs"));

    // Merging unrelated histories fails without --allow-unrelated-histories and succeeds with it
    run(&root, &["switch", "--", "main"]).unwrap();
    assert!(run(&root, &["merge", "--no-edit", "--", "refs/heads/docs"]).is_err());
    run(&root, &["merge", "--no-edit", "--allow-unrelated-histories", "--", "refs/heads/docs"]).unwrap();
    assert!(dir.path().join("doc.md").exists());
}

#[test]
fn edge_empty_commit_and_already_applied_cherry_pick() {
    let dir = tempfile::tempdir().unwrap();
    let root = init_repo(&dir);
    let c1 = commit_file(&root, "a.txt", "1\n", "c1");
    run(&root, &["commit", "--allow-empty", "-m", "empty marker"]).unwrap();
    let empty_sha = head_sha(&root).unwrap();
    assert_ne!(empty_sha, c1);
    assert_eq!(load(&root).unwrap().commits[0].subject, "empty marker");

    // Cherry-picking an already-applied commit produces an empty cherry-pick error
    let c2 = commit_file(&root, "b.txt", "2\n", "c2");
    assert!(run(&root, &["cherry-pick", "--end-of-options", &c2]).is_err());
    let _ = run(&root, &["cherry-pick", "--abort"]);
}

#[cfg(unix)]
#[test]
fn edge_symlink_preservation_and_editor_rejection() {
    let dir = tempfile::tempdir().unwrap();
    let root = init_repo(&dir);
    commit_file(&root, "target.txt", "hello\n", "target");
    std::os::unix::fs::symlink("target.txt", dir.path().join("link.txt")).unwrap();
    run(&root, &["add", "--", "link.txt"]).unwrap();
    run(&root, &["commit", "-m", "add symlink"]).unwrap();

    // Text editor must refuse symlinks
    assert!(read_working_tree_file(&root, "link.txt").is_err());
    // Git stores symlink target bytes
    assert_eq!(show_file_bytes(&root, "HEAD", "link.txt").unwrap(), b"target.txt");
}

#[cfg(unix)]
#[test]
fn edge_executable_mode_only_change_rejected_by_hunk_patch_and_marked_whole_file() {
    use std::os::unix::fs::PermissionsExt;
    let dir = tempfile::tempdir().unwrap();
    let root = init_repo(&dir);
    commit_file(&root, "run.sh", "#!/bin/sh\necho hi\n", "script");

    std::fs::set_permissions(dir.path().join("run.sh"), std::fs::Permissions::from_mode(0o755)).unwrap();
    let diff = run(&root, &["diff", "--", "run.sh"]).unwrap();
    assert!(diff.contains("new mode 100755"));
    assert!(apply_hunk(&root, &diff, 0, false).is_err());

    let units = extract_diff_hunks(&diff, &["run.sh".into()]);
    assert_eq!(units.len(), 1);
    assert!(units[0].whole_file);
}

#[test]
fn edge_deeply_nested_paths_and_quoted_filename_in_untracked_diff() {
    let dir = tempfile::tempdir().unwrap();
    let root = init_repo(&dir);
    let deep = "a/b/c/d/e/file with spaces.txt";
    commit_file(&root, deep, "deep\n", "deep file");
    assert_eq!(show_file_bytes(&root, "HEAD", deep).unwrap(), b"deep\n");

    let quoted_diff = format_untracked_file_diff("sub/a\"b\tc.txt", "line1\n");
    assert!(quoted_diff.contains("\"a/sub/a\\\"b\\tc.txt\""));
    assert!(quoted_diff.contains("+++ \"b/sub/a\\\"b\\tc.txt\""));
}

#[test]
fn edge_file_replaced_by_directory_and_vice_versa() {
    let dir = tempfile::tempdir().unwrap();
    let root = init_repo(&dir);
    commit_file(&root, "entry", "i am a file\n", "file entry");

    std::fs::remove_file(dir.path().join("entry")).unwrap();
    std::fs::create_dir_all(dir.path().join("entry")).unwrap();
    std::fs::write(dir.path().join("entry/child.txt"), "inside dir\n").unwrap();

    let repo = load(&root).unwrap();
    assert!(repo.files.iter().any(|f| f.path == "entry" || f.path == "entry/child.txt"));
    run(&root, &["add", "-A"]).unwrap();
    run(&root, &["commit", "-m", "replace file with dir"]).unwrap();
    assert_eq!(show_file_bytes(&root, "HEAD", "entry/child.txt").unwrap(), b"inside dir\n");
}

#[test]
fn edge_case_only_filename_rename() {
    let dir = tempfile::tempdir().unwrap();
    let root = init_repo(&dir);
    commit_file(&root, "readme.txt", "hello\n", "lowercase");
    run(&root, &["mv", "-f", "readme.txt", "README.txt"]).unwrap();
    run(&root, &["commit", "-m", "uppercase rename"]).unwrap();
    let files = commit_paths(&root, "HEAD", true).unwrap();
    assert!(files.iter().any(|p| p == "README.txt"));
    assert!(!files.iter().any(|p| p == "readme.txt"));
}

#[test]
fn edge_delete_modify_conflict_both_directions() {
    let dir = tempfile::tempdir().unwrap();
    let root = init_repo(&dir);
    commit_file(&root, "a.txt", "base\n", "base");
    commit_file(&root, "b.txt", "base\n", "base2");

    run(&root, &["switch", "-c", "side"]).unwrap();
    run(&root, &["rm", "--", "a.txt"]).unwrap();
    std::fs::write(dir.path().join("b.txt"), "theirs modified\n").unwrap();
    run(&root, &["add", "--", "b.txt"]).unwrap();
    run(&root, &["commit", "-m", "side delete a modify b"]).unwrap();

    run(&root, &["switch", "--", "main"]).unwrap();
    std::fs::write(dir.path().join("a.txt"), "ours modified\n").unwrap();
    run(&root, &["add", "--", "a.txt"]).unwrap();
    run(&root, &["rm", "--", "b.txt"]).unwrap();
    run(&root, &["commit", "-m", "main modify a delete b"]).unwrap();

    assert!(run(&root, &["merge", "--no-edit", "--", "refs/heads/side"]).is_err());
    // Resolve a.txt with theirs (delete), b.txt with theirs (keep modified)
    resolve_conflict_side(&root, "a.txt", true).unwrap();
    resolve_conflict_side(&root, "b.txt", true).unwrap();
    assert!(!dir.path().join("a.txt").exists());
    assert_eq!(std::fs::read_to_string(dir.path().join("b.txt")).unwrap(), "theirs modified\n");
    run(&root, &["commit", "--no-edit"]).unwrap();
    assert!(!load(&root).unwrap().has_conflicts());
}

#[test]
fn edge_binary_merge_conflict_rejected_by_text_editor_resolved_by_side() {
    let dir = tempfile::tempdir().unwrap();
    let root = init_repo(&dir);
    std::fs::write(dir.path().join("img.bin"), [0u8, 1, 2, 3]).unwrap();
    run(&root, &["add", "--", "img.bin"]).unwrap();
    run(&root, &["commit", "-m", "base bin"]).unwrap();

    run(&root, &["switch", "-c", "side"]).unwrap();
    std::fs::write(dir.path().join("img.bin"), [0u8, 9, 9, 9]).unwrap();
    run(&root, &["add", "--", "img.bin"]).unwrap();
    run(&root, &["commit", "-m", "side bin"]).unwrap();

    run(&root, &["switch", "--", "main"]).unwrap();
    std::fs::write(dir.path().join("img.bin"), [0u8, 5, 5, 5]).unwrap();
    run(&root, &["add", "--", "img.bin"]).unwrap();
    run(&root, &["commit", "-m", "main bin"]).unwrap();

    assert!(run(&root, &["merge", "--no-edit", "--", "refs/heads/side"]).is_err());
    assert!(ConflictEdit::open(&root, "img.bin".into()).is_err());
    resolve_conflict_side(&root, "img.bin", true).unwrap();
    assert_eq!(std::fs::read(dir.path().join("img.bin")).unwrap(), vec![0u8, 9, 9, 9]);
}

#[test]
fn edge_zdiff3_conflict_preserves_base_and_supports_reset_and_save() {
    let dir = tempfile::tempdir().unwrap();
    let root = init_repo(&dir);
    run(&root, &["config", "merge.conflictStyle", "zdiff3"]).unwrap();
    commit_file(&root, "z.txt", "top\nbase-val\nmid\nbase2\nend\n", "base");

    run(&root, &["switch", "-c", "side"]).unwrap();
    commit_file(&root, "z.txt", "top\nside-val\nmid\nside2\nend\n", "side");
    run(&root, &["switch", "--", "main"]).unwrap();
    commit_file(&root, "z.txt", "top\nmain-val\nmid\nmain2\nend\n", "main");
    assert!(run(&root, &["merge", "--no-edit", "--", "refs/heads/side"]).is_err());

    let mut edit = ConflictEdit::open(&root, "z.txt".into()).unwrap();
    assert_eq!(edit.total_hunks(), 2);
    assert!(edit.has_base_lines());
    assert!(!edit.is_manually_edited());

    edit.set_hunk_choice(0, HunkChoice::Ours);
    edit.set_hunk_choice(1, HunkChoice::Theirs);
    assert_eq!(edit.resolved_hunks(), 2);
    assert!(!edit.has_conflict_markers());

    edit.reset_choices();
    assert_eq!(edit.resolved_hunks(), 0);
    assert!(edit.has_conflict_markers());

    edit.accept_all(HunkChoice::Theirs);
    edit.save(&root).unwrap();
    assert_eq!(std::fs::read_to_string(dir.path().join("z.txt")).unwrap(), "top\nside-val\nmid\nside2\nend\n");
}

#[test]
fn edge_conflict_editor_rejects_save_after_external_disk_edit() {
    let dir = tempfile::tempdir().unwrap();
    let root = init_repo(&dir);
    commit_file(&root, "c.txt", "base\n", "base");
    run(&root, &["switch", "-c", "side"]).unwrap();
    commit_file(&root, "c.txt", "side\n", "side");
    run(&root, &["switch", "--", "main"]).unwrap();
    commit_file(&root, "c.txt", "main\n", "main");
    assert!(run(&root, &["merge", "--no-edit", "--", "refs/heads/side"]).is_err());

    let mut edit = ConflictEdit::open(&root, "c.txt".into()).unwrap();
    edit.set_hunk_choice(0, HunkChoice::Ours);
    std::fs::write(dir.path().join("c.txt"), "external change\n").unwrap();
    assert!(edit.save(&root).is_err());
}

#[test]
fn edge_conflict_editor_rejects_save_after_external_stage_resolution() {
    let dir = tempfile::tempdir().unwrap();
    let root = init_repo(&dir);
    commit_file(&root, "c.txt", "base\n", "base");
    run(&root, &["switch", "-c", "side"]).unwrap();
    commit_file(&root, "c.txt", "side\n", "side");
    run(&root, &["switch", "--", "main"]).unwrap();
    commit_file(&root, "c.txt", "main\n", "main");
    assert!(run(&root, &["merge", "--no-edit", "--", "refs/heads/side"]).is_err());

    let mut edit = ConflictEdit::open(&root, "c.txt".into()).unwrap();
    edit.set_hunk_choice(0, HunkChoice::Ours);
    resolve_conflict_side(&root, "c.txt", true).unwrap();
    assert!(edit.save(&root).is_err());
}

#[test]
fn edge_revert_conflict_abort_restores_clean_state() {
    let dir = tempfile::tempdir().unwrap();
    let root = init_repo(&dir);
    commit_file(&root, "r.txt", "v0\n", "v0");
    let c1 = commit_file(&root, "r.txt", "v1\n", "v1");
    commit_file(&root, "r.txt", "v2\n", "v2");

    assert!(run(&root, &["revert", "--no-edit", "--end-of-options", &c1]).is_err());
    assert_eq!(load(&root).unwrap().pending_operation, Some(PendingOperation::Revert));
    run_operation_control(&root, PendingOperation::Revert, "--abort").unwrap();
    assert_eq!(load(&root).unwrap().pending_operation, None);
    assert_eq!(std::fs::read_to_string(dir.path().join("r.txt")).unwrap(), "v2\n");
}

#[test]
fn edge_drop_commit_rejects_commit_behind_merge() {
    let dir = tempfile::tempdir().unwrap();
    let root = init_repo(&dir);
    commit_file(&root, "a.txt", "1\n", "base");
    let target = commit_file(&root, "a.txt", "2\n", "before merge");
    run(&root, &["switch", "-c", "side"]).unwrap();
    commit_file(&root, "s.txt", "s\n", "side");
    run(&root, &["switch", "--", "main"]).unwrap();
    commit_file(&root, "m.txt", "m\n", "main");
    run(&root, &["merge", "--no-ff", "--no-edit", "--", "refs/heads/side"]).unwrap();

    assert!(guard_drop_commit(&root, &target).is_err());
}

#[test]
fn edge_interactive_rebase_conflict_can_be_aborted_cleanly() {
    let dir = tempfile::tempdir().unwrap();
    let root = init_repo(&dir);
    let base = commit_file(&root, "x.txt", "v0\n", "base");
    let c1 = commit_file(&root, "x.txt", "v1\n", "c1");
    let c2 = commit_file(&root, "x.txt", "v2\n", "c2");
    let orig_head = head_sha(&root).unwrap();

    // Dropping c1 makes c2 conflict with base
    let todo = vec![format!("drop {c1} c1"), format!("pick {c2} c2")];
    assert!(run_interactive_rebase(&root, &base, &todo, &[]).is_err());
    assert_eq!(load(&root).unwrap().pending_operation, Some(PendingOperation::Rebase));
    run_operation_control(&root, PendingOperation::Rebase, "--abort").unwrap();
    assert_eq!(head_sha(&root).as_deref(), Some(orig_head.as_str()));
    assert_eq!(load(&root).unwrap().pending_operation, None);
}

#[test]
fn edge_detached_head_commit_rescued_by_new_branch() {
    let dir = tempfile::tempdir().unwrap();
    let root = init_repo(&dir);
    let c1 = commit_file(&root, "a.txt", "1\n", "c1");
    run(&root, &["switch", "--detach", "--", &c1]).unwrap();
    let detached_sha = commit_file(&root, "d.txt", "detached\n", "detached work");
    assert_eq!(current_branch(&root), None);

    run(&root, &["switch", "-c", "rescued"]).unwrap();
    assert_eq!(current_branch(&root).as_deref(), Some("rescued"));
    assert_eq!(head_of_ref(&root, "refs/heads/rescued").as_deref(), Some(detached_sha.as_str()));
}

#[test]
fn edge_stale_branch_tracking_config_after_local_ref_deleted() {
    let (_base, _bare_str, _seed, root) = seed_bare_remote();
    run(&root, &["switch", "-c", "ephemeral"]).unwrap();
    commit_file(&root, "e.txt", "e\n", "e");
    run_network_action(
        &root,
        &["push", "--set-upstream", "--", "origin", "refs/heads/ephemeral:refs/heads/ephemeral"],
    )
    .unwrap();
    run(&root, &["switch", "--", "main"]).unwrap();
    // Delete the local ref directly without removing branch.ephemeral.* config
    run(&root, &["update-ref", "-d", "refs/heads/ephemeral"]).unwrap();
    assert!(head_of_ref(&root, "refs/heads/ephemeral").is_none());
    assert!(branch_upstream(&root, "ephemeral").is_some());
    // Recreating via switch --track -c succeeds cleanly
    run(&root, &["switch", "--track", "-c", "ephemeral", "--", "refs/remotes/origin/ephemeral"]).unwrap();
    assert_eq!(current_branch(&root).as_deref(), Some("ephemeral"));
}

#[test]
fn edge_annotated_tag_peels_to_target_commit() {
    let dir = tempfile::tempdir().unwrap();
    let root = init_repo(&dir);
    let c1 = commit_file(&root, "a.txt", "1\n", "c1");
    run(&root, &["tag", "-a", "-m", "Annotated v1", "--", "v1-ann"]).unwrap();
    let tag_obj = head_of_ref(&root, "refs/tags/v1-ann").unwrap();
    assert_ne!(tag_obj, c1);
    let peeled = run(&root, &["rev-parse", "--verify", "refs/tags/v1-ann^{commit}"])
        .unwrap()
        .trim()
        .to_string();
    assert_eq!(peeled, c1);
}

#[test]
fn edge_stash_inspection_with_modified_deleted_and_untracked_files() {
    let dir = tempfile::tempdir().unwrap();
    let root = init_repo(&dir);
    commit_file(&root, "mod.txt", "old\n", "base1");
    commit_file(&root, "del.txt", "bye\n", "base2");

    std::fs::write(dir.path().join("mod.txt"), "new\n").unwrap();
    std::fs::remove_file(dir.path().join("del.txt")).unwrap();
    std::fs::write(dir.path().join("untracked.txt"), "fresh\n").unwrap();
    run(&root, &["stash", "push", "--include-untracked", "-m", "mixed stash"]).unwrap();

    let (paths, statuses) = stash_paths_and_statuses(&root, "stash@{0}").unwrap();
    assert!(paths.iter().any(|p| p == "mod.txt"));
    assert!(paths.iter().any(|p| p == "del.txt"));
    assert!(paths.iter().any(|p| p == "untracked.txt"));
    assert_eq!(statuses.get("mod.txt"), Some(&'M'));
    assert_eq!(statuses.get("del.txt"), Some(&'D'));
    assert!(stash_file_diff(&root, "stash@{0}", "mod.txt", 3, false).unwrap().contains("+new"));
    assert!(stash_file_diff(&root, "stash@{0}", "untracked.txt", 3, false).unwrap().contains("+fresh"));
}

#[test]
fn edge_stash_push_keep_index_retains_staged_changes() {
    let dir = tempfile::tempdir().unwrap();
    let root = init_repo(&dir);
    commit_file(&root, "a.txt", "base\n", "base");
    std::fs::write(dir.path().join("a.txt"), "staged\n").unwrap();
    run(&root, &["add", "--", "a.txt"]).unwrap();
    std::fs::write(dir.path().join("a.txt"), "unstaged\n").unwrap();

    run(&root, &["stash", "push", "--keep-index", "-m", "keep staged"]).unwrap();
    assert_eq!(std::fs::read_to_string(dir.path().join("a.txt")).unwrap(), "staged\n");
    assert_eq!(show_file_bytes(&root, ":0", "a.txt").unwrap(), b"staged\n");
}

#[test]
fn edge_unborn_repo_head_and_staged_review_diff() {
    let dir = tempfile::tempdir().unwrap();
    let root = init_repo(&dir);
    let repo = load(&root).unwrap();
    assert!(!repo.has_head);
    assert_eq!(head_sha(&root), None);

    std::fs::write(dir.path().join("hello.rs"), "fn main() {}\n").unwrap();
    run(&root, &["add", "--", "hello.rs"]).unwrap();
    let review = staged_review_diff(&root, Some("hello.rs")).unwrap();
    assert!(review.patch.contains("+fn main() {}"));
}

#[test]
fn edge_gitignore_negation_and_force_added_ignored_file() {
    let dir = tempfile::tempdir().unwrap();
    let root = init_repo(&dir);
    commit_file(&root, ".gitignore", "*.tmp\n!keep.tmp\n", "ignore rules");

    std::fs::write(dir.path().join("drop.tmp"), "ignored\n").unwrap();
    std::fs::write(dir.path().join("keep.tmp"), "tracked\n").unwrap();
    let repo = load(&root).unwrap();
    assert!(repo.files.iter().any(|f| f.path == "keep.tmp"));
    assert!(!repo.files.iter().any(|f| f.path == "drop.tmp"));

    // Force-adding an ignored file stages it cleanly
    run(&root, &["add", "-f", "--", "drop.tmp"]).unwrap();
    assert!(load(&root).unwrap().files.iter().any(|f| f.path == "drop.tmp" && f.is_staged()));
}

#[test]
fn edge_mixed_crlf_lf_save_produces_clean_crlf_without_double_cr() {
    let dir = tempfile::tempdir().unwrap();
    let root = init_repo(&dir);
    let p = dir.path().join("win.txt");
    std::fs::write(&p, "one\r\ntwo\r\n").unwrap();
    let (_txt, eol) = read_working_tree_file(&root, "win.txt").unwrap();
    assert_eq!(eol, "\r\n");

    save_working_tree_file(&root, "win.txt", "one\r\nmixed\nthree\r\n", eol).unwrap();
    let bytes = std::fs::read(&p).unwrap();
    assert_eq!(bytes, b"one\r\nmixed\r\nthree\r\n");
    assert!(!bytes.windows(3).any(|w| w == b"\r\r\n"));
}

#[test]
fn edge_dirty_submodule_preserved_by_discard_all_changes() {
    let dir = tempfile::tempdir().unwrap();
    let root = init_repo(&dir);
    commit_file(&root, "a.txt", "clean\n", "base");

    let sub_dir = tempfile::tempdir().unwrap();
    let sub_root = init_repo(&sub_dir);
    commit_file(&sub_root, "sub.txt", "sub-clean\n", "sub init");
    run(&root, &["-c", "protocol.file.allow=always", "submodule", "add", "--", &sub_root, "mods/sub"]).unwrap();
    run(&root, &["commit", "-m", "add sub"]).unwrap();

    // Dirty both parent and submodule
    std::fs::write(dir.path().join("a.txt"), "parent-dirty\n").unwrap();
    std::fs::write(dir.path().join("mods/sub/sub.txt"), "sub-dirty\n").unwrap();

    discard_all_changes(&root).unwrap();
    assert_eq!(std::fs::read_to_string(dir.path().join("a.txt")).unwrap(), "clean\n");
    assert_eq!(std::fs::read_to_string(dir.path().join("mods/sub/sub.txt")).unwrap(), "sub-dirty\n");
}

#[test]
fn edge_multiple_conflicts_partial_resolution_keeps_conflict_state_until_all_resolved() {
    let dir = tempfile::tempdir().unwrap();
    let root = init_repo(&dir);
    commit_file(&root, "one.txt", "base1\n", "b1");
    commit_file(&root, "two.txt", "base2\n", "b2");

    run(&root, &["switch", "-c", "side"]).unwrap();
    commit_file(&root, "one.txt", "side1\n", "s1");
    commit_file(&root, "two.txt", "side2\n", "s2");

    run(&root, &["switch", "--", "main"]).unwrap();
    commit_file(&root, "one.txt", "main1\n", "m1");
    commit_file(&root, "two.txt", "main2\n", "m2");

    assert!(run(&root, &["merge", "--no-edit", "--", "refs/heads/side"]).is_err());
    assert_eq!(load(&root).unwrap().files.iter().filter(|f| f.is_conflicted()).count(), 2);

    resolve_conflict_side(&root, "one.txt", false).unwrap();
    let mid = load(&root).unwrap();
    assert!(mid.has_conflicts());
    assert_eq!(mid.files.iter().filter(|f| f.is_conflicted()).count(), 1);

    resolve_conflict_side(&root, "two.txt", true).unwrap();
    assert!(!load(&root).unwrap().has_conflicts());
    run(&root, &["commit", "--no-edit"]).unwrap();
    assert_eq!(load(&root).unwrap().pending_operation, None);
}

#[test]
fn edge_unset_local_config_handles_valueless_boolean_and_duplicate_values() {
    let dir = tempfile::tempdir().unwrap();
    let root = init_repo(&dir);
    let cfg_path = dir.path().join(".git/config");
    let mut cfg = std::fs::read_to_string(&cfg_path).unwrap();
    cfg.push_str("\n[custom]\n\tflag\n\tdup = same\n\tdup = same\n");
    std::fs::write(&cfg_path, cfg).unwrap();

    unset_local_config_entry(&root, "custom.flag", "").unwrap();
    unset_local_config_entry(&root, "custom.dup", "same").unwrap();
    let entries = list_local_config(&root).unwrap();
    assert!(!entries.iter().any(|(k, _)| k == "custom.flag"));
    assert!(!entries.iter().any(|(k, _)| k == "custom.dup"));
}

#[test]
fn edge_extract_diff_hunks_picks_destination_on_modified_copy() {
    let diff = "\
diff --git a/orig.rs b/copy.rs
similarity index 80%
copy from orig.rs
copy to copy.rs
--- a/orig.rs
+++ b/copy.rs
@@ -1 +1,2 @@
 fn a() {}
+fn b() {}
";
    let hunks = extract_diff_hunks(diff, &["copy.rs".into()]);
    assert_eq!(hunks.len(), 1);
    assert_eq!(hunks[0].path, "copy.rs");
    assert!(hunks[0].whole_file);
}

#[test]
fn edge_atomic_config_replace_all_handles_duplicate_single_valued_keys() {
    let dir = tempfile::tempdir().unwrap();
    let root = init_repo(&dir);
    run(&root, &["config", "--add", "user.name", "Duplicate User"]).unwrap();
    edit_local_config_atomically(&root, || Ok(vec![["--replace-all", "user.name", "Clean User"]]))
        .unwrap();
    let vals = run(&root, &["config", "--local", "--get-all", "user.name"]).unwrap();
    assert_eq!(vals.trim(), "Clean User");
}

// ============================================================================
// 10. Dedicated Merge & Conflict Resolution Tests
// ============================================================================

#[test]
fn merge_custom_marker_size_gt_7_preserves_markdown_underlines_and_saves() {
    let dir = tempfile::tempdir().unwrap();
    let root = init_repo(&dir);
    commit_file(&root, ".gitattributes", "*.md conflict-marker-size=9\n", "attrs");
    commit_file(&root, "README.md", "Title\n=======\nbase body\n", "base");

    run(&root, &["switch", "-c", "side"]).unwrap();
    commit_file(&root, "README.md", "Side Title\n=======\nside body\n", "side");

    run(&root, &["switch", "--", "main"]).unwrap();
    commit_file(&root, "README.md", "Main Title\n=======\nmain body\n", "main");

    assert!(run(&root, &["merge", "--no-edit", "--", "refs/heads/side"]).is_err());

    let mut edit = ConflictEdit::open(&root, "README.md".into()).unwrap();
    assert_eq!(edit.marker_size, 9);
    assert_eq!(edit.total_hunks(), 1);
    assert!(edit.has_conflict_markers());

    edit.set_hunk_choice(0, HunkChoice::Ours);
    assert!(!edit.has_conflict_markers(), "legitimate 7-char underline must not trigger marker warning");
    edit.save(&root).unwrap();
    assert_eq!(
        std::fs::read_to_string(dir.path().join("README.md")).unwrap(),
        "Main Title\n=======\nmain body\n"
    );
}

#[test]
fn merge_custom_marker_size_lt_7_parses_and_guards_markers() {
    let dir = tempfile::tempdir().unwrap();
    let root = init_repo(&dir);
    commit_file(&root, ".gitattributes", "*.txt conflict-marker-size=5\n", "attrs");
    commit_file(&root, "short.txt", "base\n", "base");

    run(&root, &["switch", "-c", "side"]).unwrap();
    commit_file(&root, "short.txt", "side\n", "side");

    run(&root, &["switch", "--", "main"]).unwrap();
    commit_file(&root, "short.txt", "main\n", "main");

    assert!(run(&root, &["merge", "--no-edit", "--", "refs/heads/side"]).is_err());

    let mut edit = ConflictEdit::open(&root, "short.txt".into()).unwrap();
    assert_eq!(edit.marker_size, 5);
    assert_eq!(edit.total_hunks(), 1);
    assert!(edit.has_conflict_markers());
    assert!(edit.save(&root).is_err());

    edit.set_hunk_choice(0, HunkChoice::Theirs);
    assert!(!edit.has_conflict_markers());
    edit.save(&root).unwrap();
    assert_eq!(std::fs::read_to_string(dir.path().join("short.txt")).unwrap(), "side\n");
}

#[test]
fn merge_nested_markers_do_not_split_outer_hunk_prematurely() {
    let text = "\
<<<<<<<<< HEAD
outer ours line 1
=======
outer ours line 2
=========
outer theirs line 1
>>>>>>>>> branch
";
    let segments = parse_conflict_segments_with_size(text, 9);
    assert_eq!(segments.len(), 1);
    let ConflictSegment::Conflict(hunk) = &segments[0] else {
        panic!("expected conflict hunk");
    };
    assert_eq!(hunk.marker_len, 9);
    assert_eq!(hunk.ours, vec!["outer ours line 1", "=======", "outer ours line 2"]);
    assert_eq!(hunk.theirs, vec!["outer theirs line 1"]);
}

#[test]
fn merge_unresolved_hunk_preserves_custom_marker_length_when_other_hunk_resolved() {
    let text = "\
<<<<<<<<< HEAD
a1
=========
b1
>>>>>>>>> side
common
<<<<<<<<< HEAD
a2
=========
b2
>>>>>>>>> side
";
    let mut segments = parse_conflict_segments_with_size(text, 9);
    if let ConflictSegment::Conflict(h) = &mut segments[0] {
        h.choice = HunkChoice::Ours;
    }
    let rendered = render_conflict_segments(&segments, true);
    assert!(rendered.contains("<<<<<<<<< HEAD\na2\n=========\nb2\n>>>>>>>>> side\n"));
}

#[test]
fn merge_squash_succeeds_even_when_merge_ff_only_configured() {
    let dir = tempfile::tempdir().unwrap();
    let root = init_repo(&dir);
    run(&root, &["config", "merge.ff", "only"]).unwrap();
    commit_file(&root, "a.txt", "base\n", "base");

    run(&root, &["switch", "-c", "side"]).unwrap();
    commit_file(&root, "b.txt", "1\n", "s1");
    commit_file(&root, "b.txt", "2\n", "s2");

    run(&root, &["switch", "--", "main"]).unwrap();
    run_history_action(&root, &["merge", "--no-edit", "--ff", "--squash", "--", "refs/heads/side"]).unwrap();
    assert!(load(&root).unwrap().files.iter().any(|f| f.path == "b.txt" && f.is_staged()));
    run(&root, &["commit", "-m", "squashed under ff=only"]).unwrap();
    assert_eq!(load(&root).unwrap().commits[0].parents.len(), 1);
}

#[test]
fn merge_undo_with_reset_keep_leaves_clean_tree_for_immediate_remerge() {
    let dir = tempfile::tempdir().unwrap();
    let root = init_repo(&dir);
    commit_file(&root, "a.txt", "base\n", "base");
    run(&root, &["switch", "-c", "side"]).unwrap();
    commit_file(&root, "added.txt", "new\n", "side add");
    run(&root, &["switch", "--", "main"]).unwrap();
    let pre_merge = commit_file(&root, "main.txt", "m\n", "main diverge");

    run_history_action(&root, &["merge", "--no-edit", "--", "refs/heads/side"]).unwrap();
    assert!(dir.path().join("added.txt").exists());

    // Undo merge with --keep leaves working tree clean so immediate re-merge succeeds
    run(&root, &["reset", "--keep", "--no-recurse-submodules", &pre_merge]).unwrap();
    assert!(!dir.path().join("added.txt").exists());
    assert!(load(&root).unwrap().files.is_empty());

    run_history_action(&root, &["merge", "--no-edit", "--no-ff", "--", "refs/heads/side"]).unwrap();
    assert_eq!(load(&root).unwrap().commits[0].parents.len(), 2);
}

#[test]
fn merge_run_history_action_blocks_dirty_tracked_tree_but_allows_ff_only() {
    let dir = tempfile::tempdir().unwrap();
    let root = init_repo(&dir);
    commit_file(&root, "a.txt", "base\n", "base");
    run(&root, &["switch", "-c", "side"]).unwrap();
    commit_file(&root, "b.txt", "side\n", "side");
    run(&root, &["switch", "--", "main"]).unwrap();

    // Dirty tracked file blocks regular merge
    std::fs::write(dir.path().join("a.txt"), "dirty\n").unwrap();
    assert!(run_history_action(&root, &["merge", "--no-edit", "--", "refs/heads/side"]).is_err());

    // Non-overlapping --ff-only is allowed
    run_history_action(&root, &["merge", "--no-edit", "--ff-only", "--", "refs/heads/side"]).unwrap();
    assert!(dir.path().join("b.txt").exists());
}

#[test]
fn merge_continue_via_run_operation_control_completes_resolved_merge() {
    let dir = tempfile::tempdir().unwrap();
    let root = init_repo(&dir);
    commit_file(&root, "f.txt", "base\n", "base");
    run(&root, &["switch", "-c", "side"]).unwrap();
    commit_file(&root, "f.txt", "side\n", "side");
    run(&root, &["switch", "--", "main"]).unwrap();
    commit_file(&root, "f.txt", "main\n", "main");

    assert!(run_history_action(&root, &["merge", "--no-edit", "--", "refs/heads/side"]).is_err());
    assert_eq!(load(&root).unwrap().pending_operation, Some(PendingOperation::Merge));
    // --continue must fail while still conflicted
    assert!(run_operation_control(&root, PendingOperation::Merge, "--continue").is_err());

    let mut edit = ConflictEdit::open(&root, "f.txt".into()).unwrap();
    edit.set_hunk_choice(0, HunkChoice::BothOursFirst);
    edit.save(&root).unwrap();
    run(&root, &["add", "--", "f.txt"]).unwrap();

    run_operation_control(&root, PendingOperation::Merge, "--continue").unwrap();
    let repo = load(&root).unwrap();
    assert_eq!(repo.pending_operation, None);
    assert_eq!(repo.commits[0].parents.len(), 2);
}

#[test]
fn merge_add_add_and_both_deleted_conflicts_resolve_cleanly() {
    let dir = tempfile::tempdir().unwrap();
    let root = init_repo(&dir);
    commit_file(&root, "drop.txt", "will be dropped\n", "base");

    run(&root, &["switch", "-c", "side"]).unwrap();
    run(&root, &["rm", "--", "drop.txt"]).unwrap();
    commit_file(&root, "both.txt", "side added\n", "side");

    run(&root, &["switch", "--", "main"]).unwrap();
    run(&root, &["rm", "--", "drop.txt"]).unwrap();
    commit_file(&root, "both.txt", "main added\n", "main");

    assert!(run(&root, &["merge", "--no-edit", "--", "refs/heads/side"]).is_err());
    let mut edit = ConflictEdit::open(&root, "both.txt".into()).unwrap();
    assert_eq!(edit.total_hunks(), 1);
    edit.set_hunk_choice(0, HunkChoice::BothOursFirst);
    edit.save(&root).unwrap();
    run(&root, &["add", "--", "both.txt"]).unwrap();
    run_operation_control(&root, PendingOperation::Merge, "--continue").unwrap();
    assert_eq!(
        std::fs::read_to_string(dir.path().join("both.txt")).unwrap(),
        "main added\nside added\n"
    );
}

#[test]
fn merge_commit_first_parent_inspection_and_cherry_pick_m1() {
    let dir = tempfile::tempdir().unwrap();
    let root = init_repo(&dir);
    let base = commit_file(&root, "base.txt", "base\n", "base");

    run(&root, &["switch", "-c", "side"]).unwrap();
    commit_file(&root, "feat.txt", "feature line\n", "feat");

    run(&root, &["switch", "--", "main"]).unwrap();
    commit_file(&root, "main.txt", "main line\n", "main");
    run(&root, &["merge", "--no-ff", "--no-edit", "--", "refs/heads/side"]).unwrap();
    let merge_sha = head_sha(&root).unwrap();

    let paths = commit_paths(&root, &merge_sha, false).unwrap();
    assert!(paths.iter().any(|p| p == "feat.txt"));
    let statuses = commit_file_statuses(&root, &merge_sha).unwrap();
    assert_eq!(statuses.get("feat.txt"), Some(&'A'));
    let stats = commit_file_numstat(&root, &merge_sha).unwrap();
    assert_eq!(stats.get("feat.txt"), Some(&(1, 0)));

    // Cherry-pick the merge commit onto a fresh branch with -m 1
    run(&root, &["switch", "-c", "backport", "--", &base]).unwrap();
    run_history_action(&root, &["cherry-pick", "-m", "1", "--end-of-options", &merge_sha]).unwrap();
    assert_eq!(std::fs::read_to_string(dir.path().join("feat.txt")).unwrap(), "feature line\n");
}

// ============================================================================
// 11. Dedicated Rebase & Interactive Rebase Tests
// ============================================================================

#[test]
fn rebase_interactive_reword_persists_across_conflict_and_continue() {
    let dir = tempfile::tempdir().unwrap();
    let root = init_repo(&dir);
    let base = commit_file(&root, "x.txt", "v0\n", "base");
    let c1 = commit_file(&root, "x.txt", "v1\n", "c1");
    let c2 = commit_file(&root, "x.txt", "v2\n", "c2 conflict");
    let c3 = commit_file(&root, "y.txt", "y\n", "old c3 msg");

    // Dropping c1 makes c2 conflict with base; c3 is a subsequent reword
    let todo = vec![
        format!("drop {c1} c1"),
        format!("pick {c2} c2 conflict"),
        format!("reword {c3} old c3 msg"),
    ];
    assert!(run_interactive_rebase(&root, &base, &todo, &["custom c3 after conflict".into()]).is_err());
    assert_eq!(load(&root).unwrap().pending_operation, Some(PendingOperation::Rebase));

    let mut edit = ConflictEdit::open(&root, "x.txt".into()).unwrap();
    edit.set_hunk_choice(0, HunkChoice::Theirs);
    edit.save(&root).unwrap();
    run(&root, &["add", "--", "x.txt"]).unwrap();

    run_operation_control(&root, PendingOperation::Rebase, "--continue").unwrap();
    assert_eq!(load(&root).unwrap().pending_operation, None);
    let subjects = run(&root, &["log", "--format=%s", &format!("{base}..HEAD")]).unwrap();
    assert_eq!(subjects.lines().collect::<Vec<_>>(), vec!["custom c3 after conflict", "c2 conflict"]);
}

#[test]
fn rebase_interactive_reword_preserves_hash_prefixed_message() {
    let dir = tempfile::tempdir().unwrap();
    let root = init_repo(&dir);
    let base = commit_file(&root, "a.txt", "base\n", "base");
    let c1 = commit_file(&root, "a.txt", "v1\n", "old msg");

    let todo = vec![format!("reword {c1} old msg")];
    run_interactive_rebase(&root, &base, &todo, &["#123 Fix login flow".into()]).unwrap();
    let msg = run(&root, &["show", "-s", "--format=%s", "HEAD"]).unwrap();
    assert_eq!(msg.trim(), "#123 Fix login flow");
}

#[test]
fn rebase_interactive_skip_conflicting_reword_preserves_next_reword_message() {
    let dir = tempfile::tempdir().unwrap();
    let root = init_repo(&dir);
    let base = commit_file(&root, "x.txt", "v0\n", "base");
    let c1 = commit_file(&root, "x.txt", "v1\n", "c1");
    let c2 = commit_file(&root, "x.txt", "v2\n", "c2 conflicting reword");
    let c3 = commit_file(&root, "y.txt", "y\n", "c3 reword");

    let todo = vec![
        format!("drop {c1} c1"),
        format!("reword {c2} c2 conflicting reword"),
        format!("reword {c3} c3 reword"),
    ];
    assert!(
        run_interactive_rebase(
            &root,
            &base,
            &todo,
            &["skipped c2 message".into(), "kept c3 message".into()],
        )
        .is_err()
    );
    assert_eq!(load(&root).unwrap().pending_operation, Some(PendingOperation::Rebase));

    // Skip the conflicting c2 reword -> c3 must still receive "kept c3 message"
    run_operation_control(&root, PendingOperation::Rebase, "--skip").unwrap();
    // After skip, git may finish directly or pause if needed; ensure reword applied
    if load(&root).unwrap().pending_operation == Some(PendingOperation::Rebase) {
        run_operation_control(&root, PendingOperation::Rebase, "--continue").unwrap();
    }
    assert_eq!(load(&root).unwrap().pending_operation, None);
    let subjects = run(&root, &["log", "--format=%s", &format!("{base}..HEAD")]).unwrap();
    assert_eq!(subjects.lines().collect::<Vec<_>>(), vec!["kept c3 message"]);
}

#[test]
fn rebase_interactive_reorder_commits_changes_history_order() {
    let dir = tempfile::tempdir().unwrap();
    let root = init_repo(&dir);
    let base = commit_file(&root, "base.txt", "0\n", "base");
    let c1 = commit_file(&root, "one.txt", "1\n", "first");
    let c2 = commit_file(&root, "two.txt", "2\n", "second");

    let todo = vec![format!("pick {c2} second"), format!("pick {c1} first")];
    run_interactive_rebase(&root, &base, &todo, &[]).unwrap();
    let subjects = run(&root, &["log", "--format=%s", &format!("{base}..HEAD")]).unwrap();
    assert_eq!(subjects.lines().collect::<Vec<_>>(), vec!["first", "second"]);
}

#[test]
fn rebase_standard_via_run_history_action_replays_commits_linearly() {
    let dir = tempfile::tempdir().unwrap();
    let root = init_repo(&dir);
    commit_file(&root, "base.txt", "base\n", "base");
    run(&root, &["switch", "-c", "feature"]).unwrap();
    commit_file(&root, "feat.txt", "f\n", "feat commit");
    run(&root, &["switch", "--", "main"]).unwrap();
    let main_tip = commit_file(&root, "main.txt", "m\n", "main commit");

    run(&root, &["switch", "--", "feature"]).unwrap();
    run_history_action(
        &root,
        &["rebase", "--no-update-refs", "--no-autostash", "--", "refs/heads/main"],
    )
    .unwrap();
    let parent = run(&root, &["rev-parse", "HEAD^"]).unwrap().trim().to_string();
    assert_eq!(parent, main_tip);
    assert!(dir.path().join("feat.txt").exists() && dir.path().join("main.txt").exists());
}

#[test]
fn rebase_conflict_resolve_and_continue_completes_rebase() {
    let dir = tempfile::tempdir().unwrap();
    let root = init_repo(&dir);
    commit_file(&root, "shared.txt", "base\n", "base");
    run(&root, &["switch", "-c", "feature"]).unwrap();
    commit_file(&root, "shared.txt", "feature\n", "feat edit");
    run(&root, &["switch", "--", "main"]).unwrap();
    commit_file(&root, "shared.txt", "main\n", "main edit");

    run(&root, &["switch", "--", "feature"]).unwrap();
    assert!(
        run_history_action(
            &root,
            &["rebase", "--no-update-refs", "--no-autostash", "--", "refs/heads/main"],
        )
        .is_err()
    );
    assert_eq!(load(&root).unwrap().pending_operation, Some(PendingOperation::Rebase));

    let mut edit = ConflictEdit::open(&root, "shared.txt".into()).unwrap();
    edit.set_hunk_choice(0, HunkChoice::BothOursFirst);
    edit.save(&root).unwrap();
    run(&root, &["add", "--", "shared.txt"]).unwrap();

    run_operation_control(&root, PendingOperation::Rebase, "--continue").unwrap();
    assert_eq!(load(&root).unwrap().pending_operation, None);
    assert_eq!(current_branch(&root).as_deref(), Some("feature"));
    assert_eq!(std::fs::read_to_string(dir.path().join("shared.txt")).unwrap(), "main\nfeature\n");
}

#[test]
fn rebase_undo_with_reset_keep_leaves_clean_tree_for_immediate_rerebase() {
    let dir = tempfile::tempdir().unwrap();
    let root = init_repo(&dir);
    commit_file(&root, "base.txt", "base\n", "base");
    run(&root, &["switch", "-c", "feature"]).unwrap();
    let pre_rebase = commit_file(&root, "feat.txt", "f\n", "feat");
    run(&root, &["switch", "--", "main"]).unwrap();
    commit_file(&root, "main.txt", "m\n", "main");

    run(&root, &["switch", "--", "feature"]).unwrap();
    run_history_action(
        &root,
        &["rebase", "--no-update-refs", "--no-autostash", "--", "refs/heads/main"],
    )
    .unwrap();
    assert!(dir.path().join("main.txt").exists());

    run(&root, &["reset", "--keep", "--no-recurse-submodules", &pre_rebase]).unwrap();
    assert!(!dir.path().join("main.txt").exists());
    assert!(load(&root).unwrap().files.is_empty());

    run_history_action(
        &root,
        &["rebase", "--no-update-refs", "--no-autostash", "--", "refs/heads/main"],
    )
    .unwrap();
    assert!(dir.path().join("main.txt").exists());
}

#[test]
fn rebase_drop_commit_guard_catches_replayed_obstruction_with_clear_error() {
    let dir = tempfile::tempdir().unwrap();
    let root = init_repo(&dir);
    commit_file(&root, "base.txt", "base\n", "base");
    let drop_target = commit_file(&root, "mid.txt", "mid\n", "drop me");
    commit_file(&root, "replayed.txt", "from later commit\n", "later");
    // Delete replayed.txt in a later commit? No, even simpler: create untracked file matching
    // a path added by a commit AFTER drop_target, then remove it in HEAD so it's untracked in worktree.
    run(&root, &["rm", "--", "replayed.txt"]).unwrap();
    run(&root, &["commit", "-m", "remove replayed"]).unwrap();
    std::fs::write(dir.path().join("replayed.txt"), "local untracked file\n").unwrap();

    let err = guard_drop_commit(&root, &drop_target).unwrap_err();
    assert!(err.starts_with("Drop commit would overwrite"), "unexpected error: {err}");
}

#[test]
fn stash_rename_preserves_both_neighbors_and_contents() {
    let dir = tempfile::tempdir().unwrap();
    let root = init_repo(&dir);
    commit_file(&root, "file", "base", "base");
    for value in ["old", "middle", "top"] {
        std::fs::write(dir.path().join("file"), value).unwrap();
        run(&root, &["stash", "push", "-m", value]).unwrap();
    }
    let before = stash_entries(&root).unwrap().1;
    amend_stash_message(&root, "stash@{1}", "new name").unwrap();
    let (messages, ids) = stash_entries(&root).unwrap();
    assert_eq!(ids.len(), 3);
    assert_eq!(ids[0], before[0]);
    assert_eq!(ids[2], before[2]);
    assert!(messages[1].contains("new name"));
    assert_eq!(run(&root, &["show", "stash@{1}:file"]).unwrap(), "middle");
}

#[cfg(unix)]
#[test]
fn failed_recompose_preserves_edits_from_hook() {
    use std::os::unix::fs::PermissionsExt;
    let dir = tempfile::tempdir().unwrap();
    let root = init_repo(&dir);
    commit_file(&root, "file", "base\n", "base");
    let tip = commit_file(&root, "file", "next\n", "next");
    let diff = run(&root, &["show", "--format=", "HEAD", "--"]).unwrap();
    let units = extract_diff_hunks(&diff, &["file".into()]);
    let hook = dir.path().join(".git/hooks/pre-commit");
    std::fs::create_dir_all(hook.parent().unwrap()).unwrap();
    std::fs::write(&hook, "#!/bin/sh\necho edited > file\nexit 1\n").unwrap();
    std::fs::set_permissions(&hook, std::fs::Permissions::from_mode(0o755)).unwrap();
    run(&root, &["config", "core.hooksPath", ".git/hooks"]).unwrap();
    let plan = vec![("replacement".into(), String::new(), vec![units[0].id.clone()])];
    assert!(apply_composed_hunk_commits(&root, &units, &plan, true, false).is_err());
    assert_eq!(head_sha(&root), Some(tip));
    assert_eq!(std::fs::read_to_string(dir.path().join("file")).unwrap(), "edited\n");
    assert_eq!(run(&root, &["diff", "--cached"]).unwrap(), "");
}

#[test]
fn draft_save_rechecks_disk_including_line_endings_and_deletion() {
    let dir = tempfile::tempdir().unwrap();
    let root = init_repo(&dir);
    let file = dir.path().join("draft.txt");
    std::fs::write(&file, "a\r\nb\n").unwrap();
    let (_, eol, original) = editor_snapshot(&root, "draft.txt").unwrap();
    let save = || save_editor_snapshot(&root, "draft.txt", "new\n", eol, &original);
    for other in ["outside edit", "a\r\nb\r\n"] {
        std::fs::write(&file, other).unwrap();
        assert!(save().is_err());
        assert_eq!(std::fs::read_to_string(&file).unwrap(), other);
    }
    std::fs::remove_file(&file).unwrap();
    assert!(save().is_err());
    assert!(!file.exists());
    std::fs::write(&file, &original).unwrap();
    let saved = save().unwrap();
    assert_eq!(saved, "new\r\n");
    save_editor_snapshot(&root, "draft.txt", "again\n", eol, &saved).unwrap();
    assert_eq!(std::fs::read_to_string(file).unwrap(), "again\r\n");
}

#[test]
fn exports_leave_existing_files_intact_and_failed_archives_unpublished() {
    let dir = tempfile::tempdir().unwrap();
    let root = init_repo(&dir);
    let tip = commit_file(&root, "tracked", "hello", "initial");
    let file = dir.path().join("saved.zip");
    let name = file.to_str().unwrap();
    assert!(export_commit_archive(&root, "missing", name).is_err());
    assert!(!file.exists());
    export_patch(&file, b"keep this").unwrap();
    assert!(export_patch(&file, b"new").is_err());
    assert!(export_commit_archive(&root, &tip, name).is_err());
    assert_eq!(std::fs::read(file).unwrap(), b"keep this");
}

#[test]
fn interactive_rebase_squash_without_reword_drops_git_template() {
    let dir = tempfile::tempdir().unwrap();
    let root = init_repo(&dir);
    let base = commit_file(&root, "a.txt", "0\n", "base");
    let c1 = commit_file(&root, "a.txt", "1\n", "first change");
    let c2 = commit_file(&root, "a.txt", "2\n", "second change");

    run_interactive_rebase(&root, &base, &[format!("pick {c1}"), format!("squash {c2}")], &[]).unwrap();
    let message = run(&root, &["log", "-1", "--format=%B"]).unwrap();
    assert_eq!(message.trim(), "first change\n\nsecond change");
}

#[test]
fn interactive_rebase_squash_conflict_continue_drops_git_template() {
    let dir = tempfile::tempdir().unwrap();
    let root = init_repo(&dir);
    let base = commit_file(&root, "a.txt", "0\n", "base");
    let c1 = commit_file(&root, "a.txt", "1\n", "dropped change");
    let c2 = commit_file(&root, "b.txt", "b\n", "first change");
    let c3 = commit_file(&root, "a.txt", "2\n", "second change");

    let todo = [format!("drop {c1}"), format!("pick {c2}"), format!("squash {c3}")];
    assert!(run_interactive_rebase(&root, &base, &todo, &[]).is_err());
    std::fs::write(dir.path().join("a.txt"), "2\n").unwrap();
    run(&root, &["add", "a.txt"]).unwrap();
    run_operation_control(&root, PendingOperation::Rebase, "--continue").unwrap();
    let message = run(&root, &["log", "-1", "--format=%B"]).unwrap();
    assert_eq!(message.trim(), "first change\n\nsecond change");
}

#[test]
fn revert_preserves_ignored_files_the_commit_stopped_tracking() {
    let dir = tempfile::tempdir().unwrap();
    let root = init_repo(&dir);
    let env = dir.path().join(".env");
    let first = commit_file(&root, ".env", "old\n", "track env");
    run(&root, &["rm", "--cached", "--", ".env"]).unwrap();
    let untrack = commit_file(&root, ".gitignore", ".env\n", "stop tracking env");
    std::fs::write(&env, "secret\n").unwrap();

    for flag in ["--no-edit", "--no-commit"] {
        let error = run_history_action(&root, &["revert", flag, "--end-of-options", &untrack]).unwrap_err();
        assert!(error.contains(".env"), "{error}");
        assert_eq!(std::fs::read_to_string(&env).unwrap(), "secret\n");
        assert_eq!(head_sha(&root).unwrap(), untrack);
    }

    // The same revert works once the ignored file is out of the way.
    std::fs::remove_file(&env).unwrap();
    run_history_action(&root, &["revert", "--no-edit", "--end-of-options", &untrack]).unwrap();
    assert_eq!(std::fs::read_to_string(&env).unwrap(), "old\n");
    // A root commit has no parent to check.
    run_history_action(&root, &["revert", "--no-edit", "--end-of-options", &first]).unwrap();
    assert!(!env.exists());
}

#[test]
fn revert_merge_preserves_ignored_files_the_merge_stopped_tracking() {
    let dir = tempfile::tempdir().unwrap();
    let root = init_repo(&dir);
    let env = dir.path().join(".env");
    commit_file(&root, ".env", "old\n", "track env");
    run(&root, &["switch", "-c", "side"]).unwrap();
    run(&root, &["rm", "--cached", "--", ".env"]).unwrap();
    commit_file(&root, ".gitignore", ".env\n", "stop tracking env");
    std::fs::remove_file(&env).unwrap();
    run(&root, &["switch", "--", "main"]).unwrap();
    run(&root, &["merge", "--no-ff", "--no-edit", "--", "refs/heads/side"]).unwrap();
    let merge = head_sha(&root).unwrap();
    std::fs::write(&env, "secret\n").unwrap();

    let error = run_history_action(&root, &["revert", "-m", "1", "--no-edit", "--end-of-options", &merge]).unwrap_err();
    assert!(error.contains(".env"), "{error}");
    assert_eq!(std::fs::read_to_string(&env).unwrap(), "secret\n");
}

#[test]
fn undo_restores_files_after_reset_hard_cherry_pick_and_revert() {
    let dir = tempfile::tempdir().unwrap();
    let root = init_repo(&dir);
    let file = dir.path().join("f.txt");
    let c1 = commit_file(&root, "f.txt", "one\n", "one");
    let c2 = commit_file(&root, "f.txt", "two\n", "two");
    let undo = |label: &str, target: &str| {
        run(&root, &["reset", undo_reset_mode(label), "--no-recurse-submodules", target])
    };

    run(&root, &["reset", "--hard", &c1]).unwrap();
    undo("Reset Hard", &c2).unwrap();
    assert_eq!(std::fs::read_to_string(&file).unwrap(), "two\n");
    assert!(run(&root, &["status", "--porcelain"]).unwrap().is_empty());

    run_history_action(&root, &["revert", "--no-edit", "--end-of-options", &c2]).unwrap();
    undo("Revert", &c2).unwrap();
    assert_eq!(std::fs::read_to_string(&file).unwrap(), "two\n");
    assert!(run(&root, &["status", "--porcelain"]).unwrap().is_empty());

    // Edits made since the action are never overwritten.
    run(&root, &["reset", "--hard", &c1]).unwrap();
    std::fs::write(&file, "edited\n").unwrap();
    assert!(undo("Reset Hard", &c2).is_err());
    assert_eq!(std::fs::read_to_string(&file).unwrap(), "edited\n");

    // Undoing a commit still keeps its changes in the work tree.
    for label in ["Commit", "Reset Soft", "Reset Mixed"] {
        assert_eq!(undo_reset_mode(label), "--mixed");
    }
    assert_eq!(undo_reset_mode("Cherry-pick"), "--keep");
}

#[test]
fn merge_editor_accepts_heading_underlines_but_not_leftover_separators() {
    let dir = tempfile::tempdir().unwrap();
    let root = init_repo(&dir);
    commit_file(&root, "R.md", "Title\n=======\nbase\n", "base");
    run(&root, &["switch", "-c", "side"]).unwrap();
    commit_file(&root, "R.md", "Title\n=======\nside\n", "side");
    run(&root, &["switch", "--", "main"]).unwrap();
    commit_file(&root, "R.md", "Title\n=======\nmain\n", "main");
    assert!(run(&root, &["merge", "--no-edit", "--", "refs/heads/side"]).is_err());

    let mut edit = ConflictEdit::open(&root, "R.md".into()).unwrap();
    assert!(edit.has_conflict_markers());
    edit.text = "Title\n=======\nmain\n=======\nside\n".into();
    assert!(edit.has_conflict_markers());
    assert!(edit.save(&root).is_err());
    edit.set_hunk_choice(0, HunkChoice::BothOursFirst);
    assert!(!edit.has_conflict_markers());
    edit.save(&root).unwrap();
    assert_eq!(std::fs::read_to_string(dir.path().join("R.md")).unwrap(), "Title\n=======\nmain\nside\n");

    // A file whose conflicts were partly cleaned up elsewhere stays blocked.
    std::fs::write(dir.path().join("R.md"), "Title\n=======\nmain\n=======\nside\n").unwrap();
    run(&root, &["reset", "--hard"]).unwrap();
    assert!(run(&root, &["merge", "--no-edit", "--", "refs/heads/side"]).is_err());
    std::fs::write(dir.path().join("R.md"), "Title\n=======\nmain\n=======\nside\n").unwrap();
    assert!(ConflictEdit::open(&root, "R.md".into()).unwrap().has_conflict_markers());
    std::fs::write(dir.path().join("R.md"), "Title\n=======\nmain\n").unwrap();
    assert!(!ConflictEdit::open(&root, "R.md".into()).unwrap().has_conflict_markers());
}

#[test]
fn saving_mixed_line_endings_changes_only_edited_lines() {
    let restore = |original: &str, text: &str| restore_line_endings(original, text, "\r\n");
    let mixed = "a\nb\r\nc\nd\n";
    assert_eq!(restore(mixed, "a\nb\nc\nd\n"), mixed);
    assert_eq!(restore(mixed, "a\nB\nc\nD\n"), "a\nB\r\nc\nD\n");
    assert_eq!(restore(mixed, "a\nb\nnew\nc\nd\n"), "a\nb\r\nnew\r\nc\nd\n");
    assert_eq!(restore(mixed, "a\nc\nd\n"), "a\nc\nd\n");
    assert_eq!(restore(mixed, "x\na\nb\nc\ny\nd"), "x\na\nb\r\nc\ny\nd");
    assert_eq!(restore(mixed, ""), "");
    assert_eq!(restore("a\r\nb\nend", "a\nb\nend\nmore\n"), "a\r\nb\nend\nmore\n");
    // Consistent files keep one style.
    assert_eq!(restore("a\r\nb\r\n", "a\nx\nb\n"), "a\r\nx\r\nb\r\n");
    assert_eq!(restore_line_endings("a\n", "a\nb\n", "\n"), "a\nb\n");
    // A region too large to compare line by line still ends correctly.
    let original: String = (0..3000).map(|i| format!("o{i}\r\n")).collect::<String>() + "tail\n";
    let text: String = (0..3000).map(|i| format!("n{i}\n")).collect::<String>() + "tail\n";
    let expected: String = (0..3000).map(|i| format!("n{i}\r\n")).collect::<String>() + "tail\n";
    assert_eq!(restore(&original, &text), expected);
}

#[test]
fn loaded_fingerprint_reveals_changes_made_after_loading() {
    let dir = tempfile::tempdir().unwrap();
    let root = init_repo(&dir);
    commit_file(&root, "a.txt", "1\n", "one");
    let repo = load_with_fingerprint(&root, 10).unwrap();
    let stamp = open_file_stamp(&root, Some("a.txt"));
    let loaded = join_fingerprint(repo.fingerprint.as_deref().unwrap(), &stamp);
    assert_eq!(repo_fingerprint(&root, Some("a.txt")).unwrap(), loaded);
    std::fs::write(dir.path().join("a.txt"), "changed\n").unwrap();
    assert_ne!(repo_fingerprint(&root, Some("a.txt")).unwrap(), loaded);
}

/// Sets up a signing program that records each call and accepts every signature.
#[cfg(unix)]
pub(crate) fn use_fake_gpg(root: &str, tools: &Path) -> std::path::PathBuf {
    use std::os::unix::fs::PermissionsExt;
    let log = tools.join("calls");
    let program = tools.join("gpg");
    std::fs::write(&program, format!(
        "#!/bin/sh\necho call >> '{}'\ncase \"$*\" in\n*--verify*) echo '[GNUPG:] GOODSIG 0123456789ABCDEF Test Signer'; echo '[GNUPG:] TRUST_FULLY';;\n*) cat >/dev/null; echo '[GNUPG:] SIG_CREATED ' >&2; printf -- '-----BEGIN PGP SIGNATURE-----\\nx\\n-----END PGP SIGNATURE-----\\n';;\nesac\n",
        log.display()
    )).unwrap();
    std::fs::set_permissions(&program, std::fs::Permissions::from_mode(0o755)).unwrap();
    run(root, &["config", "gpg.program", program.to_str().unwrap()]).unwrap();
    log
}

#[cfg(unix)]
#[test]
fn history_never_verifies_signatures_but_single_commits_do() {
    let dir = tempfile::tempdir().unwrap();
    let tools = tempfile::tempdir().unwrap();
    let root = init_repo(&dir);
    let log = use_fake_gpg(&root, tools.path());
    run(&root, &["commit", "--allow-empty", "-S", "-m", "signed"]).unwrap();
    std::fs::remove_file(&log).unwrap();

    let (commits, _) = history(&root, 10).unwrap();
    assert_eq!(commits[0].subject, "signed");
    assert!(!log.exists(), "loading history must not run the signature helper");
    assert_eq!(commit_signature(&root, &commits[0].id), Some(("G".into(), "Test Signer".into())));
    assert!(log.exists());
}

#[cfg(unix)]
#[test]
fn credentials_go_only_to_the_server_that_asked() {
    use crate::test_server::TestServer;
    let dir = tempfile::tempdir().unwrap();
    let root = init_repo(&dir);
    // "alice:s3cret" in the Basic format Git sends.
    let expected = "Authorization: Basic YWxpY2U6czNjcmV0\r\n";

    let server = TestServer::start(vec![(401, String::new()), (404, String::new())]);
    let url = format!("{}/repo.git", server.url);
    run_with_credentials(&root, &["ls-remote", "--", &url], "alice", "s3cret", false, &url).unwrap_err();
    let requests = server.requests();
    assert!(!requests[0].contains("Authorization"));
    assert!(requests[1].contains(expected), "{requests:?}");

    let other = TestServer::start(vec![(401, String::new()), (404, String::new())]);
    let other_url = format!("{}/repo.git", other.url);
    let error = run_with_credentials(&root, &["ls-remote", "--", &other_url], "alice", "s3cret", false, &url).unwrap_err();
    assert!(!error.contains("s3cret"));
    assert!(other.requests().iter().all(|request| !request.contains("Authorization")));

    for (user, password, url) in [("a\nb", "p", url.as_str()), ("a", "p\0", &url), ("a", "p", "ssh://host/repo")] {
        assert!(run_with_credentials(&root, &["ls-remote", "--", &other_url], user, password, false, url).is_err());
    }
}

#[test]
fn a_damaged_branch_does_not_hide_the_repository() {
    let dir = tempfile::tempdir().unwrap();
    let root = init_repo(&dir);
    commit_file(&root, "a.txt", "a\n", "one");
    run(&root, &["branch", "other"]).unwrap();
    for (n, name) in ["broken", "also broken é".replace(' ', "-").as_str()].iter().enumerate() {
        std::fs::write(dir.path().join(".git/refs/heads").join(name), format!("{:040}\n", n + 1)).unwrap();
    }
    let repo = load(&root).unwrap();
    assert_eq!(repo.commits.len(), 1);
    assert_eq!(repo.branches, ["also-broken-é", "broken", "main", "other"]);
    assert_eq!(contributors(&root).unwrap().len(), 1);
    assert!(branch_exclusive_commit_ids(&root, "refs/heads/other", 10).unwrap().is_empty());
    // The damaged branches can be removed again.
    run(&root, &["branch", "-D", "--", "broken", "also-broken-é"]).unwrap();
    assert_eq!(load(&root).unwrap().branches, ["main", "other"]);
}

#[test]
fn git_errors_are_shown_without_confusing_advice() {
    use std::os::unix::process::ExitStatusExt;
    let failed = |text: &str| git_failure(std::process::ExitStatus::from_raw(256), "", text);
    assert!(failed("git: 'lfs' is not a git command. See 'git --help'.\n\nThe most similar command is\n\trefs\n").starts_with("Git LFS is not installed."));
    assert_eq!(failed("fatal: '/' is not valid\nhint: See this\nhint: Disable this message with \"git config set x\"\n"), "fatal: '/' is not valid\nhint: See this");
}

#[test]
fn git_is_started_directly_and_the_usual_way_if_it_has_moved() {
    let version = |mut cmd: Command| String::from_utf8(cmd.arg("--version").output().unwrap().stdout).unwrap();
    let usual = version(Command::new("git"));
    assert!(usual.starts_with("git version"));
    assert_eq!(version(git_command()), usual);
    let moved = DirectGit { program: "/nowhere/git".into(), env: Vec::new() };
    assert_eq!(DirectGit::command(Some(&moved)).get_program(), "git");
    assert_eq!(DirectGit::command(None).get_program(), "git");
    // Hooks see the same variables either way.
    let Some(direct) = DirectGit::find() else { return };
    let seen = |mut cmd: Command| {
        let show = r#"alias.show-vars=!printf '%s|' "$SDKROOT" "$CPATH" "$LIBRARY_PATH" "$MANPATH""#;
        String::from_utf8(cmd.args(["-c", show, "show-vars"]).output().unwrap().stdout).unwrap()
    };
    assert_ne!(DirectGit::command(Some(&direct)).get_program(), "git");
    assert_eq!(seen(DirectGit::command(Some(&direct))), seen(Command::new("git")));
}

#[test]
fn unfinished_operations_are_found_in_a_folder_with_a_line_break() {
    let dir = tempfile::tempdir().unwrap();
    for name in ["plain", "line\nbreak"] {
        let root = dir.path().join(name);
        std::fs::create_dir(&root).unwrap();
        let root = root.to_str().unwrap();
        run(root, &["init"]).unwrap();
        assert_eq!(pending_operation(root), None);
        std::fs::write(git_state_path(root, "REVERT_HEAD").unwrap(), "").unwrap();
        assert_eq!(pending_operation(root), Some(PendingOperation::Revert), "{name:?}");
        let names = ["index", "MERGE_MSG"];
        assert_eq!(git_state_paths(root, &names).unwrap(), names.map(|name| git_state_path(root, name).unwrap()));
    }
}

#[test]
fn a_search_is_stopped_when_it_is_cancelled() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().to_str().unwrap().to_owned();
    run(&root, &["init"]).unwrap();
    commit_file(&root, "a.txt", "needle\n", "first");
    // Git waits for this file forever, like a very long search.
    let endless = dir.path().join("endless");
    assert!(Command::new("mkfifo").arg(&endless).status().unwrap().success());
    run(&root, &["config", "include.path", endless.to_str().unwrap()]).unwrap();
    let cancel = Cancel::default();
    let search = std::thread::spawn({
        let (root, cancel) = (root.clone(), cancel.clone());
        move || {
            cancel.watch_this_thread();
            grep_files(&root, "needle")
        }
    });
    let running = || {
        let list = Command::new("ps").args(["-A", "-o", "args="]).output().unwrap();
        String::from_utf8_lossy(&list.stdout).lines().any(|line| line.contains(&root) && line.contains(" grep "))
    };
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(10);
    while !running() {
        assert!(std::time::Instant::now() < deadline, "the search did not start");
    }
    assert!(!search.is_finished());
    cancel.request();
    assert_eq!(search.join().unwrap().unwrap_err(), CANCELLED);
    assert!(!running());
}

#[cfg(unix)]
#[test]
fn files_that_cannot_be_edited_are_explained() {
    use std::os::unix::fs::PermissionsExt;
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().to_str().unwrap();
    run(root, &["init"]).unwrap();
    let write = |name: &str| std::fs::write(dir.path().join(name), "text\n").unwrap();
    std::fs::create_dir(dir.path().join("folder")).unwrap();
    ["plain", "locked", "draft", "folder/draft"].into_iter().for_each(write);
    std::os::unix::fs::symlink("plain", dir.path().join("link")).unwrap();
    std::fs::set_permissions(dir.path().join("locked"), std::fs::Permissions::from_mode(0o000)).unwrap();
    for (path, editable, reason) in [
        ("plain", true, None),
        ("link", false, Some("symbolic link")),
        ("gone", false, Some("no longer exists")),
        ("locked", true, Some("permission")),
        ("folder", false, Some("Only regular files")),
    ] {
        assert_eq!(is_editable_file(root, path), editable, "{path}");
        match (editor_snapshot(root, path), reason) {
            (Ok(_), None) => {}
            (Err(error), Some(reason)) => assert!(error.contains(reason) && !error.contains("os error"), "{error}"),
            (result, _) => panic!("{path}: {result:?}"),
        }
    }
    // A file, or its whole folder, can be deleted while it is being edited.
    std::fs::remove_file(dir.path().join("draft")).unwrap();
    std::fs::remove_dir_all(dir.path().join("folder")).unwrap();
    for path in ["draft", "folder/draft"] {
        let error = save_editor_snapshot(root, path, "new\n", "\n", "text\n").unwrap_err();
        assert!(error.contains("deleted on disk"), "{error}");
        assert!(!dir.path().join(path).exists());
    }
}
