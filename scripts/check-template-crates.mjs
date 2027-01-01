// Checks that each crate of the template in this project is still as the template made it. Generation and the
// update write the record `template.toml`, with a digest of each crate and of each of its files. This script
// computes every digest again and compares. It needs no network. Where Git is there, it says which files to
// leave out. Generation and the update use the functions of this file, so that all three count the same way.
//
// usage: node scripts/check-template-crates.mjs
// exit:  0 ok, 1 a crate is not as the record says, 3 the record is missing or cannot be read
import { spawnSync } from 'node:child_process';
import { createHash } from 'node:crypto';
import { existsSync, lstatSync, readFileSync, readdirSync, readlinkSync, realpathSync } from 'node:fs';
import { join } from 'node:path';
import { pathToFileURL } from 'node:url';

export const RECORD = 'template.toml';
// How the name of each crate of the template starts. It is cut from a full name, because generation gives the
// project's name to the template's name wherever that stands alone in a script.
export const PREFIX = 'mcpref-core'.slice(0, -'core'.length);
const CRATE = new RegExp(`^${PREFIX}[a-z0-9]+(-[a-z0-9]+)*$`);
// In the template itself, three folders with such a name are not crates that a project keeps as they are: one
// that only the template uses, and the two that take the project's name.
export const NOT_KEPT = ['conformance', 'custom', 'custom-events'].map((tail) => PREFIX + tail);
const RESTORE = `restore it with \`git restore ${RECORD}\`. If Git never had it, generate the project anew: nothing can write the record later`;

export class Stop extends Error {
  constructor(code, message, fix) {
    super(message);
    this.code = code;
    this.fix = fix;
  }
}

export const isCrateName = (name) => CRATE.test(name);
const isFolder = (path) => lstatSync(path, { throwIfNoEntry: false })?.isDirectory() ?? false;

// The folders in `crates` of `root` that are named as a crate of the template.
export function templateCrates(root, leftOut = []) {
  const folder = join(root, 'crates');
  if (!isFolder(folder)) return [];
  return readdirSync(folder).filter((name) => isCrateName(name) && !leftOut.includes(name)).sort();
}

// Every file below a crate, with `/` in each path. Cargo puts build output into `target` at the top.
function walk(folder, under = '') {
  return readdirSync(join(folder, under), { withFileTypes: true }).flatMap((entry) => {
    const path = under ? `${under}/${entry.name}` : entry.name;
    if (entry.isDirectory()) return entry.name === '.git' || path === 'target' ? [] : walk(folder, path);
    return entry.name === '.DS_Store' ? [] : [path];
  });
}

// The paths among these that Git ignores. None when Git is not there, or when `root` is in no repository.
function ignored(root, paths) {
  if (paths.length === 0) return new Set();
  const run = spawnSync('git', ['-C', root, 'check-ignore', '-z', '--stdin'], { input: `${paths.join('\0')}\0`, encoding: 'utf8', maxBuffer: 1 << 26 });
  return run.status === 0 ? new Set(run.stdout.split('\0').filter(Boolean)) : new Set();
}

// The files of each named crate that count: all but build output and what Git ignores. Each crate has to be a folder.
export function crateFiles(root, crates) {
  const found = new Map(crates.map((crate) => [crate, walk(join(root, 'crates', crate)).sort()]));
  const out = ignored(root, [...found].flatMap(([crate, files]) => files.map((file) => `crates/${crate}/${file}`)));
  for (const [crate, files] of found) found.set(crate, files.filter((file) => !out.has(`crates/${crate}/${file}`)));
  return found;
}

// The commit that the folder `root` is at, when it is the top of a Git folder of its own. Empty when that is not
// known: a commit of a folder around it would say nothing about the template.
export function commitOf(root) {
  const git = (...args) => {
    const run = spawnSync('git', ['-C', root, ...args], { encoding: 'utf8' });
    return run.status === 0 ? run.stdout.trim() : '';
  };
  const top = git('rev-parse', '--show-toplevel');
  if (top === '' || realpathSync(top) !== realpathSync(root)) return '';
  return git('rev-parse', '--verify', '--quiet', 'HEAD');
}

// A link counts by where it points, and never by what is there. No crate of the template holds one.
function bytesOf(path) {
  const kind = lstatSync(path);
  if (kind.isSymbolicLink()) return Buffer.from(`link to ${readlinkSync(path)}`);
  return kind.isFile() ? readFileSync(path) : Buffer.from('not a file');
}

const sha = (hash) => `sha256:${hash.digest('hex')}`;

// For each named crate: a digest of each file, and one of the whole crate. That one is SHA-256 over the files
// in the order of their paths, and each file adds its path, its length, and its bytes.
export function digests(root, crates) {
  const out = new Map();
  for (const [crate, paths] of crateFiles(root, crates)) {
    const whole = createHash('sha256');
    const files = new Map();
    for (const path of paths) {
      const bytes = bytesOf(join(root, 'crates', crate, path));
      whole.update(`${path}\0${bytes.length}\0`).update(bytes);
      files.set(path, sha(createHash('sha256').update(bytes)));
    }
    out.set(crate, { digest: sha(whole), files });
  }
  return out;
}

// The text of a record. A string of JSON is also a string of TOML.
export function recordText({ version, commit, name, namespace, description, features, crates }) {
  const s = JSON.stringify;
  const lines = [
    '# The record of the template that this project was made from. Generation and the update write it.',
    '# Do not edit it. `scripts/check-template-crates.mjs` compares the crates of the template with it.',
    `version = ${s(version)}`,
    `commit = ${s(commit)}`,
    `name = ${s(name)}`,
    `namespace = ${s(namespace)}`,
    `description = ${s(description)}`,
    `features = [${features.map((feature) => s(feature)).join(', ')}]`,
  ];
  for (const crate of [...crates.keys()].sort()) {
    const { digest, files } = crates.get(crate);
    lines.push('', `[crates.${crate}]`, `digest = ${s(digest)}`, '', `[crates.${crate}.files]`);
    for (const path of [...files.keys()].sort()) lines.push(`${s(path)} = ${s(files.get(path))}`);
  }
  return `${lines.join('\n')}\n`;
}

const TEXTS = ['version', 'commit', 'name', 'namespace', 'description'];
const isDigest = (value) => typeof value === 'string' && /^sha256:[0-9a-f]{64}$/.test(value);
// A path inside a crate: it never starts at the root, and never leaves the crate.
const isInside = (path) => !path.includes('\\') && path.split('/').every((part) => part !== '' && part !== '.' && part !== '..');

// Reads a record as `recordText` writes it. It refuses every other line, so that a record never names a path
// outside the crates of the template.
export function readRecord(text) {
  const record = { crates: new Map() };
  let crate = null;
  let files = null;
  for (const [at, raw] of text.split('\n').entries()) {
    const line = raw.trim();
    if (line === '' || line.startsWith('#')) continue;
    const bad = () => new Stop(3, `line ${at + 1} of ${RECORD} cannot be read`, RESTORE);
    const table = /^\[crates\.([a-z0-9-]+)(\.files)?\]$/.exec(line);
    if (table) {
      if (!isCrateName(table[1])) throw bad();
      if (!record.crates.has(table[1])) record.crates.set(table[1], { digest: '', files: new Map() });
      crate = record.crates.get(table[1]);
      files = table[2] ? crate.files : null;
      continue;
    }
    const pair = /^("(?:[^"\\]|\\.)*"|[a-z]+) = (.+)$/.exec(line);
    if (!pair) throw bad();
    let key;
    let value;
    try {
      key = pair[1].startsWith('"') ? JSON.parse(pair[1]) : pair[1];
      value = JSON.parse(pair[2]);
    } catch {
      throw bad();
    }
    if (files) {
      if (!isInside(key) || !isDigest(value)) throw bad();
      files.set(key, value);
    } else if (crate) {
      if (key !== 'digest' || !isDigest(value)) throw bad();
      crate.digest = value;
    } else if (TEXTS.includes(key) && typeof value === 'string') record[key] = value;
    else if (key === 'features' && Array.isArray(value) && value.every((feature) => typeof feature === 'string')) record.features = value;
    else throw bad();
  }
  const lost = [...TEXTS, 'features'].find((key) => record[key] === undefined);
  if (lost) throw new Stop(3, `${RECORD} has no line for '${lost}'`, RESTORE);
  if (!/^\d+\.\d+\.\d+/.test(record.version)) throw new Stop(3, `${RECORD} has the version '${record.version}', which is not three numbers`, RESTORE);
  for (const [name, { digest }] of record.crates) if (!isDigest(digest)) throw new Stop(3, `${RECORD} has no digest for the crate ${name}`, RESTORE);
  return record;
}

// Reads the record of the project in `root`.
export function loadRecord(root) {
  const path = join(root, RECORD);
  if (!lstatSync(path, { throwIfNoEntry: false })?.isFile()) throw new Stop(3, `there is no ${RECORD}, which records what the template gave this project`, RESTORE);
  return readRecord(readFileSync(path, 'utf8'));
}

// What is not as the record says: an entry for each crate that differs, with the files where that is known.
export function differences(root, record) {
  const known = [...record.crates.keys()].sort();
  const path = (crate) => join(root, 'crates', crate);
  const now = digests(root, known.filter((crate) => isFolder(path(crate))));
  const found = [];
  for (const crate of known) {
    const then = record.crates.get(crate);
    if (!lstatSync(path(crate), { throwIfNoEntry: false })) found.push({ crate, what: `the crate ${crate} of the template is missing`, files: [] });
    else if (!now.has(crate)) found.push({ crate, what: `crates/${crate} is not a folder, and the record names it as a crate of the template`, files: [] });
    else if (now.get(crate).digest !== then.digest) {
      const here = now.get(crate).files;
      const files = [...new Set([...then.files.keys(), ...here.keys()])].sort().flatMap((file) => {
        if (!here.has(file)) return [`${file}: removed`];
        if (!then.files.has(file)) return [`${file}: added`];
        return here.get(file) === then.files.get(file) ? [] : [`${file}: changed`];
      });
      if (files.length === 0) files.push(`the digest of the crate in ${RECORD} is not that of its files`);
      found.push({ crate, what: `the crate ${crate} of the template is not as the record says`, files });
    }
  }
  for (const crate of templateCrates(root)) {
    if (!record.crates.has(crate)) found.push({ crate, what: `crates/${crate} is named as a crate of the template, and the record does not name it`, files: [] });
  }
  return found;
}

// Prints what differs, as lines that say what to do.
export function report(found) {
  for (const { what, files } of found) console.error([`Error: ${what}`, ...files.map((file) => `    ${file}`)].join('\n'));
  console.error('  Fix: put each crate back as the record has it, for example with `git restore crates/NAME`, and remove what was added.\n'
    + '       Put the code of this project in the crates that have its name, and give a crate of its own that name at the start.\n'
    + '       To get a newer crate of the template, see docs/how-to/update-from-the-template.md.');
}

function main() {
  if (!existsSync(RECORD) && existsSync('cargo-generate.toml')) {
    console.log('ok: this is the template itself. It has no record, so there is nothing to compare');
    return;
  }
  const record = loadRecord('.');
  const found = differences('.', record);
  if (found.length > 0) {
    report(found);
    process.exitCode = 1;
    return;
  }
  console.log(`ok: ${record.crates.size} crates of the template are as version ${record.version} of the template made them`);
}

if (process.argv[1] && import.meta.url === pathToFileURL(realpathSync(process.argv[1])).href) {
  try {
    main();
  } catch (error) {
    if (!(error instanceof Stop)) throw error;
    console.error(`Error: ${error.message}\n  Fix: ${error.fix}`);
    process.exitCode = error.code;
  }
}
