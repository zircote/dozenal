---
name: update-template
description: Takes a newer version of the template's crates into this project, on a branch, and reports the real result of `just check`. Use when the owner asks to update from the template, or to take a fix that the template has made.
---

# Take an update from the template

This project was made from a template. Each crate whose name starts like `mcpref-core` is the template's, and
`template.toml` records it. `scripts/update-template.mjs` replaces those crates with newer ones, and writes the
record anew. It changes nothing else. You do the rest: the workspace `Cargo.toml`, the lock file, and the crates
that have the project's name.

## Rules

- **Work on a branch.** Never put an update on the default branch.
- **Never merge.** The owner merges, or tells you to with a plain yes.
- **Never edit a crate of the template,** also not to make a check pass. If one has a fault, say so. The fix
  belongs in the template.
- **Never edit `template.toml`.** Only the script writes it.
- **Never pass a check by changing the check.** Do not edit the `justfile`, a test, or a script to get past a
  failure.
- **Report the real result.** Give the output of `just check` as it was. Never say that it passed when it
  failed or did not run.
- **When you cannot go on, stop.** Report what failed, with its output, and leave the branch as it is.

## Steps

1. **Find the newer copy.** The owner gives you a folder with a clone of the template, outside this project. If
   you have none, ask for it. The script fetches nothing, and you do not either unless the owner asks.
2. **Look at the work tree.** Run `git status --porcelain`. If it prints a line, stop and tell the owner. Do not
   commit or stash the owner's changes yourself.
3. **Start a branch.** Run `git switch -c update-template`, or use the name that the owner gives.
4. **See what would change.** Run `node scripts/update-template.mjs NEWER --dry-run`, with the folder in place of
   `NEWER`. Show the owner the list of crates.
   - If it says "Nothing to do", report that and stop.
   - If it stops with an error, report the error in full and stop. An error about a crate that is not as the
     record says means that someone edited a crate of the template. Ask the owner what to do with the edit. Do
     not undo it yourself.
5. **Run the update.** Run the same command without `--dry-run`. Commit the result by itself, so that the
   replaced crates and your repairs are two commits.
6. **Merge the workspace `Cargo.toml`.** The script lists each line that the newer template has and this project
   lacks.
   - Take the template's version of a shared dependency.
   - Add a dependency or a member that is new.
   - Keep every entry that is the project's own, and the project's own version.
   - For a crate that the update removed, remove its line in `members` and its table under
     `workspace.dependencies`.
   - Never copy the template's file over the project's.
7. **Bring the lock file up to date.** Run `cargo update --workspace`. For a version that the script lists as
   tested, run `cargo update NAME --precise VERSION`.
8. **Repair the project's crates.** The script lists each entry of the template's changelog that is marked as
   breaking. Change the crates that have the project's name to fit, with the changelog in the newer copy as the
   guide. Run `cargo build` to find what is left.
9. **Run `just check`.** Keep its output.
   - If it passes, commit.
   - If it fails in a crate of the project, repair that and run it again.
   - If it fails in a crate of the template, or you cannot repair it, stop. Report the failure with the
     output, and leave the branch as it is.
10. **Hand over.** If the owner wants a pull request, push the branch and open one. Never merge it.

## What to report

- The two versions, and the crates that were replaced, added, and removed.
- Each change that you made to `Cargo.toml`, to the lock file, and to the project's crates.
- The result of `just check`, with the output of what failed.
- What is left for the owner, and the name of the branch.

## What the update does not do

The pages, the scripts, and the workflows of this project stay as they are. If the newer template changed one
that the project needs, tell the owner. Do not copy it over.
