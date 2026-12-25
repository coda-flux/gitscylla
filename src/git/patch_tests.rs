//! Staging, unstaging, and discarding single lines, checked with many random edits.

use super::ops_tests::init_repo;
use super::*;

/// A small repeatable random number generator.
pub(crate) struct Random(pub(crate) u64);

impl Random {
    pub(crate) fn below(&mut self, limit: usize) -> usize {
        self.0 = self.0.wrapping_mul(6_364_136_223_846_793_005).wrapping_add(1_442_695_040_888_963_407);
        ((self.0 >> 33) as usize) % limit
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum Step {
    Stage,
    Unstage,
    Discard,
}

/// Some lines, and the same lines after a few random edits.
fn edit(random: &mut Random, repeated: bool) -> (Vec<String>, Vec<String>) {
    // Repeated lines tempt Git to apply a patch in the wrong place.
    let mut fresh = 0;
    let mut line = |random: &mut Random| {
        fresh += 1;
        if repeated { ["", "}", "x", "-- y", "++ z"][random.below(5)].to_string() } else { format!("line {fresh}") }
    };
    let old: Vec<_> = (0..random.below(16)).map(|_| line(random)).collect();
    let mut new = Vec::new();
    for text in &old {
        match random.below(6) {
            0 => {}
            1 => new.push(line(random)),
            2 => new.extend([line(random), text.clone()]),
            _ => new.push(text.clone()),
        }
    }
    if random.below(4) == 0 || old == new {
        new.push(line(random));
    }
    (old, new)
}

fn joined(lines: &[String]) -> String {
    lines.iter().map(|line| format!("{line}\n")).collect()
}

/// Whether `part` appears in `whole` in the same order.
fn in_order<'a>(part: impl Iterator<Item = &'a str>, whole: &[String]) -> bool {
    let mut rest = whole.iter();
    part.into_iter().all(|line| rest.any(|other| other == line))
}

/// Runs one step on random rows of random edits and checks both copies of the file.
fn check(step: Step, seed: u64, whole_blocks: bool) {
    let mut random = Random(seed);
    let dir = tempfile::tempdir().unwrap();
    let root = init_repo(&dir);
    for round in 0..15 {
        let (old, new) = edit(&mut random, whole_blocks);
        let file = dir.path().join("f.txt");
        std::fs::write(&file, joined(&old)).unwrap();
        run(&root, &["add", "f.txt"]).unwrap();
        run(&root, &["commit", "--allow-empty", "-m", "base"]).unwrap();
        std::fs::write(&file, joined(&new)).unwrap();
        let context = format!("--unified={}", [1, 2, 3, 999][random.below(4)]);
        let mut args = vec!["diff", "--no-renames", "--no-ext-diff", "--no-color", &context];
        if step == Step::Unstage {
            run(&root, &["add", "f.txt"]).unwrap();
            args.push("--cached");
        }
        let diff = run(&root, &args).unwrap();
        let rows: Vec<&str> = diff.split_terminator('\n').collect();
        let Some(first) = rows.iter().position(|row| row.starts_with("@@ ")) else {
            continue; // The edits cancelled each other out.
        };
        let is_change = |row: usize| row > first && matches!(rows[row].as_bytes().first(), Some(b'+' | b'-'));

        // Either whole runs of changed rows, or any rows at all.
        let mut chosen = Vec::new();
        let mut keep = false;
        for row in first..rows.len() {
            if !is_change(row) {
                continue;
            }
            if !whole_blocks || !is_change(row - 1) {
                keep = random.below(2) == 0;
            }
            if keep {
                chosen.push(row);
            }
        }
        if chosen.is_empty() {
            continue;
        }
        let what = format!("{step:?} seed {seed} round {round} rows {chosen:?}\n{diff}");
        let applied = match step {
            Step::Stage => stage_lines(&root, &diff, &chosen),
            Step::Unstage => unstage_lines(&root, &diff, &chosen),
            Step::Discard => discard_lines(&root, &diff, &chosen),
        };
        applied.unwrap_or_else(|error| panic!("{error}\n{what}"));
        let index = show_file(&root, "", "f.txt").unwrap();
        let on_disk = std::fs::read_to_string(&file).unwrap();
        let (result, untouched, expected) = if step == Step::Discard {
            (on_disk, index, joined(&old))
        } else {
            (index, on_disk, joined(&new))
        };
        assert_eq!(untouched, expected, "the other copy must not change\n{what}");

        // Staging adds the chosen rows. Going back also takes the rows they are paired with.
        let affected = if step == Step::Stage { chosen } else { expand_discard_targets(&diff, &chosen) };
        let is_new = |row: usize| affected.contains(&row) == (step == Step::Stage);
        if whole_blocks {
            // With all of a block or none of it, the exact text is known.
            let mut exact = Vec::new();
            let mut at = 0;
            for (row, line) in rows.iter().enumerate().skip(first) {
                if let Some(range) = line.strip_prefix("@@ -") {
                    let (start, count) = range.split(' ').next().unwrap().split_once(',').unwrap_or((range.split(' ').next().unwrap(), "1"));
                    let start: usize = start.parse().unwrap();
                    let start = if count == "0" { start } else { start - 1 };
                    exact.extend_from_slice(&old[at..start]);
                    at = start;
                    continue;
                }
                let (kind, text) = line.split_at(1);
                if kind != "+" {
                    at += 1;
                }
                if kind == " " || (kind == "+") == is_new(row) {
                    exact.push(text.to_string());
                }
            }
            exact.extend_from_slice(&old[at..]);
            assert_eq!(result, joined(&exact), "{what}");
        } else {
            let mut expected: Vec<&str> = old.iter().map(String::as_str).filter(|line| new.iter().any(|n| n == line)).collect();
            expected.extend((first..rows.len()).filter(|&row| is_change(row) && (rows[row].starts_with('+') == is_new(row))).map(|row| &rows[row][1..]));
            let mut got: Vec<&str> = result.lines().collect();
            assert!(in_order(got.iter().copied().filter(|line| old.iter().any(|o| o == line)), &old), "{result}\n{what}");
            assert!(in_order(got.iter().copied().filter(|line| new.iter().any(|n| n == line)), &new), "{result}\n{what}");
            expected.sort_unstable();
            got.sort_unstable();
            assert_eq!(got, expected, "{what}");
        }
        run(&root, &["reset", "-q", "--hard"]).unwrap();
    }
}

#[test]
fn staging_random_lines_changes_only_those_lines() {
    (1..=4).for_each(|seed| check(Step::Stage, seed, false));
}

#[test]
fn unstaging_random_lines_changes_only_those_lines() {
    (11..=14).for_each(|seed| check(Step::Unstage, seed, false));
}

#[test]
fn discarding_random_lines_changes_only_those_lines() {
    (21..=24).for_each(|seed| check(Step::Discard, seed, false));
}

#[test]
fn repeated_lines_are_changed_in_the_right_place() {
    for (step, seed) in [(Step::Stage, 31), (Step::Unstage, 41), (Step::Discard, 51)] {
        (seed..seed + 3).for_each(|seed| check(step, seed, true));
    }
}

/// A file of some length and the same file after edits that are far enough apart for several hunks.
fn long_edit(random: &mut Random, repeated: bool, ending: &str) -> (String, String) {
    let mut fresh = 0;
    let mut line = |random: &mut Random| {
        fresh += 1;
        let text = if repeated { ["", "}", "x", "-- y", "++ z", "@@ -1 +1 @@", " é", "\tz "][random.below(8)].to_string() } else { format!("line {fresh}") };
        format!("{text}{ending}")
    };
    let old: Vec<_> = (0..random.below(60)).map(|_| line(random)).collect();
    let mut new = Vec::new();
    for text in &old {
        match random.below(24) {
            0 => {}
            1 => new.push(line(random)),
            2 => new.extend([line(random), text.clone()]),
            _ => new.push(text.clone()),
        }
    }
    if random.below(4) == 0 {
        new.push(line(random));
    }
    let finish = |lines: Vec<String>, random: &mut Random| {
        let mut text = lines.concat();
        if random.below(6) == 0 {
            text.truncate(text.trim_end_matches(['\r', '\n']).len());
        }
        text
    };
    (finish(old, random), finish(new, random))
}

/// Uses the hunks of a file one at a time, in any order, until none are left.
fn check_hunks(step: Step, seed: u64) {
    let mut random = Random(seed);
    let dir = tempfile::tempdir().unwrap();
    let root = init_repo(&dir);
    run(&root, &["config", "core.autocrlf", "false"]).unwrap();
    let file = dir.path().join("f.txt");
    for round in 0..8 {
        let repeated = random.below(2) == 0;
        let ending = if random.below(3) == 0 { "\r\n" } else { "\n" };
        let (old, new) = long_edit(&mut random, repeated, ending);
        std::fs::write(&file, &old).unwrap();
        run(&root, &["add", "f.txt"]).unwrap();
        run(&root, &["commit", "--allow-empty", "-m", "base"]).unwrap();
        std::fs::write(&file, &new).unwrap();
        if step == Step::Unstage {
            run(&root, &["add", "f.txt"]).unwrap();
        }
        let mut before = usize::MAX;
        loop {
            let mut args = vec!["diff", "--no-renames", "--no-ext-diff", "--no-color"];
            if step == Step::Unstage {
                args.push("--cached");
            }
            let diff = git_output(&root, &args).unwrap().0;
            let hunks = diff.split_terminator('\n').filter(|line| line.starts_with("@@ -")).count();
            let what = format!("{step:?} seed {seed} round {round}\n{diff}");
            assert!(hunks < before, "a hunk was not used\n{what}");
            before = hunks;
            if hunks == 0 {
                break;
            }
            let index = random.below(hunks);
            match step {
                Step::Stage => apply_hunk(&root, &diff, index, false),
                Step::Unstage => apply_hunk(&root, &diff, index, true),
                Step::Discard => discard_hunk(&root, &diff, index),
            }
            .unwrap_or_else(|error| panic!("{error}\nhunk {index} of {what}"));
        }
        let index = git_output(&root, &["show", ":f.txt"]).unwrap().0;
        let on_disk = std::fs::read_to_string(&file).unwrap();
        let (left, right) = match step {
            Step::Stage => (&new, &new),
            Step::Unstage => (&old, &new),
            Step::Discard => (&old, &old),
        };
        assert!(index == *left && on_disk == *right, "{step:?} seed {seed} round {round}\n{old:?}\n{new:?}\n{index:?}\n{on_disk:?}");
    }
}

#[test]
fn random_hunks_are_used_one_at_a_time() {
    for (step, first) in [(Step::Stage, 1000), (Step::Unstage, 2000), (Step::Discard, 3000)] {
        (first..first + 2).for_each(|seed| check_hunks(step, seed));
    }
}
