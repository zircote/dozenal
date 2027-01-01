---
id: 4b68b5b0-1b76-4b1a-9e6c-9ba395cc3961
type: procedural
created: '2027-01-01T18:00:07-05:00'
diataxis_type: how-to
title: "How to take an update from the template"
description: "Replace the template's crates in a project with newer ones, and repair what is the project's own."
---

# How to take an update from the template

Do this when the template has a fix or a feature that your project should get. The update replaces the crates of the
template in your project. It does not touch the crates that have the project's name.
[Why the server is built from small crates](../explanation/how-the-server-is-built.md#two-kinds-of-crates) says which
crates are which.

An agent can do these steps for you. Each project has the skill `update-template` for it, in `.claude/skills`.

## Prerequisites

- A project that has the file `template.toml` in its root folder. If yours has none, see
  [If the project has no record](#if-the-project-has-no-record)
- The tools that [CONTRIBUTING.md](../../CONTRIBUTING.md) lists
- A terminal in the root folder of the project
- Every change committed: `git status --short` prints nothing

## Steps

1. Clone the newer template into a folder outside the project. `README.md` has its address:

   ```bash
   git clone ADDRESS ../template
   ```

   For one version and not the latest, add `--branch` and the tag of that version.

2. Start a branch:

   ```bash
   git switch -c update-template
   ```

3. See what would change:

   ```bash
   node scripts/update-template.mjs ../template --dry-run
   ```

   The command lists each crate that it would replace, add, or remove, and changes nothing. If it says
   `Nothing to do`, the project has this version or a later one, and you are done.

4. Run the update, and commit it:

   ```bash
   node scripts/update-template.mjs ../template
   git add -A
   git commit -m "chore: take the crates of the newer template"
   ```

   The command ends with a numbered list of what is left. The next three steps follow that list.

5. Merge the workspace `Cargo.toml`. For each line that the list shows, take the template's version of a shared
   dependency, and add a dependency or a member that is new. Keep every entry that is your own. For a crate that the
   update removed, remove its line under `members` and its table under `workspace.dependencies`.

6. Bring the lock file up to date:

   ```bash
   cargo update --workspace
   ```

   For a version that the list names as tested, run `cargo update NAME --precise VERSION`.

7. Repair your own crates. The list shows each entry of the template's changelog that is marked as breaking. Change
   the crates that have the project's name to fit, and run `cargo build` to find what is left.

8. Check the project, and commit:

   ```bash
   just check
   git add -A
   git commit -m "chore: fit the project to the newer template"
   ```

When `just check` ends without an error, the project has the newer crates of the template. Merge the branch as you
merge any other change.

The update leaves the pages, the scripts, and the workflows of the project as they are.

## If the update stops

The command changes nothing when it stops, and says why.

| It says | Do this |
|---|---|
| The project has changes that are not committed | Commit them, or put them away with `git stash`, and start again |
| A crate of the template is not as the record says | Someone edited a file in a crate whose name starts like `mcpref-core`. The message names each file. Move the edit into a crate of your own, put the file back with `git restore`, commit, and start again |
| There is no `template.toml` | Restore it with `git restore template.toml`. If Git never had it, see the next section |
| The folder is not a copy of the template | Give the folder of the clone from step 1 |

If `just check` fails after the update and you cannot repair it, delete the branch. Your project is then as it was.

## If the project has no record

A project that was made before the template had `template.toml` cannot take an update. Its crates were renamed and
formatted when it was made, so no command can tell your edits from the template's.

1. Make a new project with the same name and features.
2. Copy your own code into it: the files of your tools into the crate whose name ends in `-custom`, and those of your
   events into the crate whose name ends in `-custom-events`. Name each file in the `lib.rs` of its crate, as the
   samples there are named.
3. Copy the content, the pages, and the settings that you changed.
4. Run `just check`.

From then on, the new project takes updates as this page describes.
