// Takes a newer version of the template's crates into this project. NEWER is a folder with a newer copy of the
// template, such as a clone. The script replaces each crate of the template with the newer one, adds and removes
// the crates that the template added and removed, and writes the record `template.toml` anew. Then it says what
// is left to do by hand.
//
// It writes nowhere else: not to a crate of the project, its content, its pages, or the workspace `Cargo.toml`.
// It changes nothing unless every change of the project is committed and every crate of the template is as the
// record says. So Git can always bring back what it replaced. It fetches nothing, and runs nothing of NEWER.
//
// usage: node scripts/update-template.mjs NEWER [--dry-run]      --dry-run shows what would change
// exit:  0 ok, or there is nothing newer, 2 usage, 3 the project is not ready for an update,
//        4 NEWER is not as expected
import { spawnSync } from 'node:child_process';
import { copyFileSync, existsSync, lstatSync, mkdirSync, readFileSync, realpathSync, rmSync, writeFileSync } from 'node:fs';
import { dirname, join, resolve, sep } from 'node:path';
import { NOT_KEPT, PREFIX, RECORD, Stop, commitOf, crateFiles, differences, digests, isCrateName, loadRecord, recordText, report, templateCrates } from './check-template-crates.mjs';

const USAGE = 'usage: node scripts/update-template.mjs NEWER [--dry-run], where NEWER is a folder with a newer copy of the template';
const read = (path) => readFileSync(path, 'utf8');
const isFolder = (path) => lstatSync(path, { throwIfNoEntry: false })?.isDirectory() ?? false;
const isFile = (path) => lstatSync(path, { throwIfNoEntry: false })?.isFile() ?? false;
const isIn = (path, folder) => path === folder || path.startsWith(folder + sep);

// The version in the workspace `Cargo.toml` of a folder, as three numbers.
function versionOf(folder) {
  const body = /^\[workspace\.package\]\n((?:[^[\n][^\n]*\n)*)/m.exec(read(join(folder, 'Cargo.toml')))?.[1] ?? '';
  return /^version = "(\d+\.\d+\.\d+[^"]*)"$/m.exec(body)?.[1];
}
const numbers = (version) => /^(\d+)\.(\d+)\.(\d+)/.exec(version).slice(1).map(Number);
function isNewer(version, than) {
  const [a, b] = [numbers(version), numbers(than)];
  const at = a.findIndex((number, index) => number !== b[index]);
  return at >= 0 && a[at] > b[at];
}

// The folder of a crate of the template in the project. A name that could lead anywhere else is refused.
function folderOf(root, crate) {
  const path = join(root, 'crates', crate);
  if (!isCrateName(crate) || dirname(path) !== join(root, 'crates')) throw new Stop(4, `'${crate}' is not the name of a crate of the template`, 'report this fault in the template');
  return path;
}

// The lines of the workspace `Cargo.toml` of the newer template that this project does not have. Each comes with
// its table, and with the line that the project has for the same key.
function manifestLines(root, newer) {
  // The crate that only the template has, and the three that take the project's name.
  const names = `${PREFIX.slice(0, -1)}(-custom|-custom-events|-conformance)?`;
  const own = new RegExp(`"crates/${names}"`);
  const ownTable = new RegExp(`^\\[workspace\\.dependencies\\.${names}\\]$`);
  const lines = (text) => {
    let table = '';
    return text.replace(/^\s*# only: template\n[\s\S]*?^\s*# end: template\n/gm, '').split('\n').flatMap((raw) => {
      const line = raw.trim();
      if (line === '' || line.startsWith('#') || own.test(line)) return [];
      if (/^\[[^\]]+\]$/.test(line)) {
        table = line;
        return [];
      }
      if (ownTable.test(table)) return [];
      // The version and the address are the project's own.
      if (table === '[workspace.package]' && /^(version|repository) =/.test(line)) return [];
      return [{ table, line, key: /^([\w.-]+|"[^"]*")\s*=/.exec(line)?.[1] }];
    });
  };
  const mine = lines(read(join(root, 'Cargo.toml')));
  const has = new Set(mine.map(({ table, line }) => `${table}\n${line}`));
  return lines(read(join(newer, 'Cargo.toml'))).filter(({ table, line }) => !has.has(`${table}\n${line}`)).map(({ table, line, key }) => ({
    table,
    line,
    now: key === undefined ? undefined : mine.find((one) => one.table === table && one.key === key)?.line,
  }));
}

// The libraries that the newer template was tested with, in versions that the lock file of this project lacks.
function lockedVersions(root, newer) {
  const packages = (path) => (isFile(path) ? read(path).split('[[package]]').slice(1) : []).flatMap((block) => {
    const [name, version] = ['name', 'version'].map((key) => new RegExp(`^${key} = "([^"]+)"$`, 'm').exec(block)?.[1]);
    // A crate of the workspace has no source.
    return name && version && /^source = /m.test(block) ? [`${name} ${version}`] : [];
  });
  const mine = new Set(packages(join(root, 'Cargo.lock')));
  return packages(join(newer, 'Cargo.lock')).filter((one) => !mine.has(one));
}

// Each entry of the newer changelog that is marked as breaking, in a version after `from`. An entry is marked
// when it starts with `**Breaking`.
function breaking(newer, from) {
  const path = join(newer, 'CHANGELOG.md');
  if (!isFile(path)) return [];
  const found = [];
  let counts = false;
  let entry = null;
  const close = () => {
    if (entry !== null && /^- \*\*Breaking/i.test(entry[0])) found.push(entry.join('\n'));
    entry = null;
  };
  for (const line of read(path).split('\n')) {
    const heading = /^## \[([^\]]+)\]/.exec(line);
    if (heading) {
      close();
      counts = !/^\d+\.\d+\.\d+/.test(heading[1]) || isNewer(heading[1], from);
    } else if (line.startsWith('- ')) {
      close();
      if (counts) entry = [line];
    } else if (entry !== null && /^\s+\S/.test(line)) entry.push(line);
    else close();
  }
  close();
  return found;
}

function main(args) {
  const dry = args.includes('--dry-run');
  const rest = args.filter((one) => one !== '--dry-run');
  if (rest.length !== 1 || rest[0].startsWith('-')) throw new Stop(2, 'the update needs one folder', USAGE);
  if (!isFolder('crates') || !isFile('Cargo.toml')) throw new Stop(3, 'this folder is not a project', 'run this in the root folder of the project');
  if (existsSync('cargo-generate.toml')) throw new Stop(3, 'this is the template itself, and not a project that was made from it', 'run this in the root folder of a project');
  const root = realpathSync('.');
  if (realpathSync('crates') !== join(root, 'crates')) throw new Stop(3, 'the folder crates is a link', 'make it a folder of this project');

  // The newer copy: a folder of its own, with what only the template has.
  if (!existsSync(rest[0])) throw new Stop(4, `there is no folder ${rest[0]}`, USAGE);
  const newer = realpathSync(resolve(rest[0]));
  if (isIn(newer, root) || isIn(root, newer)) throw new Stop(4, `${rest[0]} has to be a folder outside this project`, 'clone the template next to this project, and give that folder');
  const lost = ['cargo-generate.toml', 'template/setup.mjs', 'Cargo.toml'].find((file) => !isFile(join(newer, file))) ?? (isFolder(join(newer, 'crates')) ? undefined : 'crates');
  if (lost) throw new Stop(4, `${rest[0]} is not a copy of the template: it has no ${lost}`, 'give the folder of a clone of the template, which has cargo-generate.toml, template/setup.mjs, Cargo.toml, and crates');
  const version = versionOf(newer);
  if (!version) throw new Stop(4, `the workspace of ${rest[0]} has no version of three numbers`, 'give the folder of a clone of the template');

  // The project: all of it committed, and each crate of the template as the record says.
  const record = loadRecord(root);
  const status = spawnSync('git', ['status', '--porcelain', '--untracked-files=all'], { encoding: 'utf8', maxBuffer: 1 << 26 });
  if (status.status !== 0) throw new Stop(3, 'Git cannot say whether this project has changes that are not committed', 'run this in a project that Git keeps, so that Git can bring back what an update replaces');
  const open = status.stdout.split('\n').filter(Boolean);
  if (open.length > 0) {
    const shown = open.slice(0, 20).map((line) => `    ${line}`).concat(open.length > 20 ? [`    and ${open.length - 20} more`] : []).join('\n');
    throw new Stop(3, `this project has changes that are not committed:\n${shown}`, 'commit them, or put them away with `git stash`, and start again. Nothing was changed');
  }
  const found = differences(root, record);
  if (found.length > 0) {
    report(found);
    throw new Stop(3, 'a crate of the template is not as the record says, and an update would overwrite that', 'do what the lines above say, commit, and start again. Nothing was changed');
  }

  if (!isNewer(version, record.version)) {
    const how = version === record.version ? 'the same version' : 'an older one';
    console.log(`Nothing to do: ${rest[0]} holds version ${version} of the template, and this project has version ${record.version}, so that is ${how}.`);
    return;
  }

  // What will change. A file of the newer copy has to be a plain file: a link could point anywhere.
  const next = templateCrates(newer, NOT_KEPT);
  for (const [crate, files] of crateFiles(newer, next)) {
    const odd = files.find((file) => !isFile(join(newer, 'crates', crate, file)));
    if (odd) throw new Stop(4, `crates/${crate}/${odd} in ${rest[0]} is not a plain file`, 'give the folder of a clean clone of the template');
  }
  const theirs = digests(newer, next);
  const replaced = next.filter((crate) => record.crates.has(crate) && record.crates.get(crate).digest !== theirs.get(crate).digest);
  const added = next.filter((crate) => !record.crates.has(crate));
  const removed = [...record.crates.keys()].filter((crate) => !next.includes(crate)).sort();
  const same = next.length - replaced.length - added.length;
  [...replaced, ...added, ...removed].forEach((crate) => folderOf(root, crate));

  console.log(`The crates of the template go from version ${record.version} to version ${version}.`);
  for (const crate of replaced) {
    const [old, now] = [record.crates.get(crate).files, theirs.get(crate).files];
    const differ = [...new Set([...old.keys(), ...now.keys()])].filter((file) => old.get(file) !== now.get(file)).length;
    console.log(`  replace  ${crate}  (${differ} of its files differ)`);
  }
  for (const crate of added) console.log(`  add      ${crate}  (new in the template)`);
  for (const crate of removed) console.log(`  remove   ${crate}  (the template no longer has it)`);
  console.log(`  keep     ${same} crates that are the same in both`);

  if (!dry) {
    try {
      for (const crate of [...replaced, ...removed]) rmSync(folderOf(root, crate), { recursive: true });
      for (const crate of [...replaced, ...added]) {
        for (const file of theirs.get(crate).files.keys()) {
          const to = join(folderOf(root, crate), file);
          mkdirSync(dirname(to), { recursive: true });
          copyFileSync(join(newer, 'crates', crate, file), to);
        }
      }
      writeFileSync(join(root, RECORD), recordText({ ...record, version, commit: commitOf(newer), crates: digests(root, next) }));
    } catch (error) {
      throw new Stop(3, `the update stopped part of the way: ${error.message}`, `bring the project back with \`git restore crates ${RECORD}\` and \`git clean -fd crates\`, and start again`);
    }
  }

  console.log(dry ? '\nDry run. Nothing was changed. An update would leave this for you:' : `\nDone: the crates and ${RECORD} are those of version ${version}. This is left for you:`);
  const lines = manifestLines(root, newer);
  if (lines.length === 0) console.log('\n1. The workspace Cargo.toml: the newer template has no line that this project lacks.');
  else {
    console.log('\n1. Merge the workspace Cargo.toml by hand. The newer template has these lines, and this project does not:');
    for (const { table, line, now } of lines) console.log(`     ${table} ${line}${now === undefined ? '' : `\n         this project has: ${now}`}`);
    console.log('   Take the template\'s versions of shared dependencies, and keep the entries that are the project\'s own.');
  }
  const locked = lockedVersions(root, newer);
  if (locked.length === 0) console.log('\n2. The lock file: it has every version that the newer template was tested with.');
  else {
    console.log('\n2. The lock file. The newer template was tested with these versions, and Cargo.lock of this project lacks them:');
    console.log(`     ${locked.join(', ')}`);
    console.log('   After the merge, run `cargo update --workspace`. To take a tested version, run `cargo update NAME --precise VERSION`.');
  }
  const marked = breaking(newer, record.version);
  if (marked.length === 0) console.log(`\n3. The changelog of the template marks no entry after version ${record.version} as breaking.`);
  else {
    console.log(`\n3. Repair the crates of this project. The changelog of the template marks this as breaking after version ${record.version}:`);
    for (const entry of marked) console.log(entry.split('\n').map((line) => `     ${line}`).join('\n'));
  }
  console.log('\n4. Run `just check`, and commit when it passes.');
  console.log('\nThe pages, the scripts, and the workflows of this project stay as they are. No update changes them.');
}

try {
  main(process.argv.slice(2));
} catch (error) {
  if (!(error instanceof Stop)) throw error;
  console.error(`Error: ${error.message}\n  Fix: ${error.fix}`);
  process.exitCode = error.code;
}
