// Builds a release with this machine's folders left out of the binaries.
// Rust keeps source paths for its error messages; without this they name the builder's
// home folder (C:\Users\<name>\.cargo\registry, ...\.rustup\toolchains).
// Usage: npm run release-build [-- tauri build options, e.g. --no-bundle]
import { spawnSync } from "node:child_process";
import { homedir } from "node:os";
import { join, resolve } from "node:path";

const home = homedir();
// rustc applies the last rule that matches, so the home folder goes first.
const maps = [
  [home, "~"],
  [process.env.CARGO_HOME || join(home, ".cargo"), "/cargo"],
  [process.env.RUSTUP_HOME || join(home, ".rustup"), "/rustup"],
  [resolve(import.meta.dirname, ".."), "/pictotoy"],
];
// Paths are matched as written, so give both slash styles and both drive-letter cases.
const flags = maps.flatMap(([from, to]) => {
  const forms = new Set([from, from.replace(/\\/g, "/"), from.replace(/^[a-z]:/, (d) => d.toUpperCase()), from.replace(/^[A-Z]:/, (d) => d.toLowerCase())]);
  return [...forms].map((f) => `--remap-path-prefix=${f}=${to}`);
});
// The encoded form keeps folders with spaces in one piece.
const given = process.env.CARGO_ENCODED_RUSTFLAGS ?? (process.env.RUSTFLAGS ?? "").split(/\s+/).filter(Boolean).join("\x1f");
const encoded = [given, ...flags].filter(Boolean).join("\x1f");
const env = { ...process.env, CARGO_ENCODED_RUSTFLAGS: encoded };
delete env.RUSTFLAGS;

const run = spawnSync("npx", ["tauri", "build", ...process.argv.slice(2)], { stdio: "inherit", env, shell: true });
process.exit(run.status ?? 1);
