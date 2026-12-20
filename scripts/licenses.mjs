// Third-party notices for what Pictotoy ships: the Rust crates linked into the app, the npm
// packages bundled into the UI, the native libraries, and the AI upscaler. Writes
//   src-tauri/licenses/THIRD_PARTY_NOTICES.txt   (installed next to the app)
//   src/generated/licenses.json                  (the in-app Licenses screen)
// and fails if anything is GPL-only.
//
//   VCPKG_ROOT=... PDFIUM_DIR=... node scripts/licenses.mjs [--target x86_64-pc-windows-msvc]
import { execFileSync } from "node:child_process";
import { existsSync, mkdirSync, readFileSync, readdirSync, statSync, writeFileSync } from "node:fs";
import { dirname, join, resolve } from "node:path";
import { fileURLToPath } from "node:url";

const root = resolve(dirname(fileURLToPath(import.meta.url)), "..");
const tauriDir = join(root, "src-tauri");
const vendor = join(tauriDir, "licenses", "vendor");
const targetArg = process.argv.indexOf("--target");
const target =
  targetArg > 0
    ? process.argv[targetArg + 1]
    : { win32: "x86_64-pc-windows-msvc", darwin: "aarch64-apple-darwin", linux: "x86_64-unknown-linux-gnu" }[process.platform];
const windows = target.includes("windows");

/** @type {{ name: string, version: string, license: string, kind: string, url?: string, note?: string, sources?: { label: string, url: string }[], texts: string[] }[]} */
const components = [];
const read = (path) => readFileSync(path, "utf8").replace(/\r\n/g, "\n").trim();
const LICENSE_FILE = /^(licen[cs]e|copying|notice|patents|unlicense)([-_.].*)?$/i;

function licenseFiles(dir, depth = 0) {
  if (!existsSync(dir)) return [];
  const found = [];
  for (const name of readdirSync(dir).sort()) {
    const path = join(dir, name);
    const stat = statSync(path);
    if (stat.isFile() && LICENSE_FILE.test(name) && stat.size < 200_000) found.push(path);
    // Vendored C sources of -sys crates carry their own notices one or two levels down.
    else if (stat.isDirectory() && depth < 2 && /^(vendor|libdeflate|libwebp|src)$/i.test(name)) found.push(...licenseFiles(path, depth + 1));
  }
  return found;
}

function fallbackText(license, authors) {
  const holders = authors?.length ? authors.join(", ") : "the authors";
  if (/MIT/.test(license))
    return `MIT License\n\nCopyright (c) ${holders}\n\nPermission is hereby granted, free of charge, to any person obtaining a copy of this software and associated documentation files (the "Software"), to deal in the Software without restriction, including without limitation the rights to use, copy, modify, merge, publish, distribute, sublicense, and/or sell copies of the Software, and to permit persons to whom the Software is furnished to do so, subject to the following conditions:\n\nThe above copyright notice and this permission notice shall be included in all copies or substantial portions of the Software.\n\nTHE SOFTWARE IS PROVIDED "AS IS", WITHOUT WARRANTY OF ANY KIND, EXPRESS OR IMPLIED, INCLUDING BUT NOT LIMITED TO THE WARRANTIES OF MERCHANTABILITY, FITNESS FOR A PARTICULAR PURPOSE AND NONINFRINGEMENT. IN NO EVENT SHALL THE AUTHORS OR COPYRIGHT HOLDERS BE LIABLE FOR ANY CLAIM, DAMAGES OR OTHER LIABILITY, WHETHER IN AN ACTION OF CONTRACT, TORT OR OTHERWISE, ARISING FROM, OUT OF OR IN CONNECTION WITH THE SOFTWARE OR THE USE OR OTHER DEALINGS IN THE SOFTWARE.`;
  if (/BSD-3-Clause/.test(license))
    return `BSD 3-Clause License\n\nCopyright (c) ${holders}\n\nRedistribution and use in source and binary forms, with or without modification, are permitted provided that the following conditions are met:\n\n1. Redistributions of source code must retain the above copyright notice, this list of conditions and the following disclaimer.\n\n2. Redistributions in binary form must reproduce the above copyright notice, this list of conditions and the following disclaimer in the documentation and/or other materials provided with the distribution.\n\n3. Neither the name of the copyright holder nor the names of its contributors may be used to endorse or promote products derived from this software without specific prior written permission.\n\nTHIS SOFTWARE IS PROVIDED BY THE COPYRIGHT HOLDERS AND CONTRIBUTORS "AS IS" AND ANY EXPRESS OR IMPLIED WARRANTIES, INCLUDING, BUT NOT LIMITED TO, THE IMPLIED WARRANTIES OF MERCHANTABILITY AND FITNESS FOR A PARTICULAR PURPOSE ARE DISCLAIMED. IN NO EVENT SHALL THE COPYRIGHT HOLDER OR CONTRIBUTORS BE LIABLE FOR ANY DIRECT, INDIRECT, INCIDENTAL, SPECIAL, EXEMPLARY, OR CONSEQUENTIAL DAMAGES (INCLUDING, BUT NOT LIMITED TO, PROCUREMENT OF SUBSTITUTE GOODS OR SERVICES; LOSS OF USE, DATA, OR PROFITS; OR BUSINESS INTERRUPTION) HOWEVER CAUSED AND ON ANY THEORY OF LIABILITY, WHETHER IN CONTRACT, STRICT LIABILITY, OR TORT (INCLUDING NEGLIGENCE OR OTHERWISE) ARISING IN ANY WAY OUT OF THE USE OF THIS SOFTWARE, EVEN IF ADVISED OF THE POSSIBILITY OF SUCH DAMAGE.`;
  if (/MPL-2\.0/.test(license)) return read(join(vendor, "MPL-2.0.txt"));
  if (/BSL-1\.0/.test(license)) return `Copyright (c) ${holders}\n\n${read(join(vendor, "BSL-1.0.txt"))}`;
  throw new Error(`no license text for "${license}"`);
}

// ---- Rust: normal (not build or dev) dependencies of the app, for the target platform.
const meta = JSON.parse(
  execFileSync("cargo", ["metadata", "--format-version", "1", "--filter-platform", target], {
    cwd: tauriDir,
    maxBuffer: 256 << 20,
    encoding: "utf8",
  }),
);
const packages = new Map(meta.packages.map((p) => [p.id, p]));
const nodes = new Map(meta.resolve.nodes.map((n) => [n.id, n]));
const reached = new Set();
const stack = [meta.resolve.root];
while (stack.length) {
  const id = stack.pop();
  if (reached.has(id)) continue;
  reached.add(id);
  for (const dep of nodes.get(id).deps) if (dep.dep_kinds.some((k) => k.kind === null)) stack.push(dep.pkg);
}
reached.delete(meta.resolve.root);
for (const id of reached) {
  const p = packages.get(id);
  const license = p.license ?? "see license file";
  const files = p.license_file ? [join(dirname(p.manifest_path), p.license_file)] : licenseFiles(dirname(p.manifest_path));
  components.push({
    name: p.name,
    version: p.version,
    license,
    kind: "Rust crate",
    url: p.repository ?? `https://crates.io/crates/${p.name}`,
    texts: files.length ? files.map(read) : [fallbackText(license, p.authors)],
  });
}

// ---- npm: runtime dependencies (bundled into the UI), with theirs.
const pkg = JSON.parse(readFileSync(join(root, "package.json"), "utf8"));
const seenNpm = new Set();
function npm(name, from, recurse = true) {
  for (let dir = from; ; dir = dirname(dir)) {
    const candidate = join(dir, "node_modules", name);
    if (existsSync(join(candidate, "package.json"))) {
      if (seenNpm.has(candidate)) return;
      seenNpm.add(candidate);
      const p = JSON.parse(readFileSync(join(candidate, "package.json"), "utf8"));
      const license = typeof p.license === "string" ? p.license : (p.license?.type ?? "see license file");
      const files = licenseFiles(candidate);
      const repo = typeof p.repository === "string" ? p.repository : p.repository?.url;
      components.push({
        name: p.name,
        version: p.version,
        license,
        kind: "npm package",
        url: repo?.replace(/^git\+/, "").replace(/\.git$/, "") ?? `https://www.npmjs.com/package/${p.name}`,
        texts: files.length ? files.map(read) : [fallbackText(license, p.author ? [typeof p.author === "string" ? p.author : p.author.name] : [])],
      });
      if (recurse) for (const dep of Object.keys(p.dependencies ?? {})) npm(dep, candidate);
      return;
    }
    if (dir === root || dirname(dir) === dir) throw new Error(`npm package ${name} not found`);
  }
}
for (const dep of Object.keys(pkg.dependencies ?? {})) npm(dep, root);
// A build tool, but its base styles (preflight) end up in the bundled CSS.
npm("tailwindcss", root, false);

// ---- Native libraries (dynamically linked or loaded).
const vcpkgRoot = process.env.VCPKG_ROOT;
const triplet = windows ? "x64-windows" : target.includes("apple") ? (target.startsWith("aarch64") ? "arm64-osx" : "x64-osx") : "x64-linux";
function vcpkgVersion(port) {
  const status = read(join(vcpkgRoot, "installed", "vcpkg", "status"));
  const block = status.split("\n\n").find((b) => b.includes(`Package: ${port}\n`) && b.includes(`Architecture: ${triplet}`) && !b.includes("Feature:"));
  return block?.match(/^Version: (.*)$/m)?.[1] ?? "";
}
const natives = [
  ["libheif", "LGPL-3.0-or-later", "https://github.com/strukturag/libheif", "HEIF/HEIC and AVIF container; dynamically linked."],
  ["libde265", "LGPL-3.0-or-later", "https://github.com/strukturag/libde265", "HEVC decoder; dynamically linked."],
  ["aom", "BSD-2-Clause (with the AOMedia Patent License 1.0)", "https://aomedia.googlesource.com/aom"],
  ["libjxl", "BSD-3-Clause", "https://github.com/libjxl/libjxl"],
  ["highway", "Apache-2.0 OR BSD-3-Clause", "https://github.com/google/highway"],
  ["brotli", "MIT", "https://github.com/google/brotli"],
  ["lcms", "MIT", "https://github.com/mm2/Little-CMS"],
  ["libraw", "CDDL-1.0 (chosen from LGPL-2.1 OR CDDL-1.0)", "https://github.com/LibRaw/LibRaw"],
  ["jasper", "JasPer-2.0", "https://github.com/jasper-software/jasper"],
  ["libjpeg-turbo", "IJG AND BSD-3-Clause AND Zlib", "https://github.com/libjpeg-turbo/libjpeg-turbo"],
  ["zlib", "Zlib", "https://zlib.net"],
];
if (!vcpkgRoot) throw new Error("set VCPKG_ROOT");
// Copyleft libraries (LGPL, CDDL) must say where their exact source is: the upstream archives the
// vcpkg port downloads, plus the port's build patches at the vcpkg commit that built them.
const COPYLEFT = new Set(["libheif", "libde265", "libraw"]);
let vcpkgCommit = "";
try {
  vcpkgCommit = execFileSync("git", ["-C", vcpkgRoot, "rev-parse", "HEAD"], { encoding: "utf8" }).trim();
} catch {}
function portSources(port, version) {
  const portfile = read(join(vcpkgRoot, "ports", port, "portfile.cmake"));
  const sources = [];
  for (const m of portfile.matchAll(/REPO\s+(\S+)\s+REF\s+"?([^"\s]+)"?/g)) {
    const ref = m[2].replace("${VERSION}", version);
    sources.push({ label: `${m[1]} ${ref}`, url: `https://github.com/${m[1]}/archive/${/^[0-9a-f]{40}$/.test(ref) ? ref : `refs/tags/${ref}`}.tar.gz` });
  }
  if (!sources.length) throw new Error(`no source archive found in the ${port} port`);
  if (vcpkgCommit) sources.push({ label: "vcpkg build patches", url: `https://github.com/microsoft/vcpkg/tree/${vcpkgCommit}/ports/${port}` });
  return sources;
}
for (const [port, license, url, note] of natives) {
  const file = join(vcpkgRoot, "installed", triplet, "share", port, "copyright");
  const version = vcpkgVersion(port);
  const sources = COPYLEFT.has(port) ? portSources(port, version) : undefined;
  components.push({ name: port, version, license, kind: "Native library", url, note, sources, texts: [read(file)] });
}
const pdfium = process.env.PDFIUM_DIR;
if (!pdfium) throw new Error("set PDFIUM_DIR");
const pdfiumVersion = Object.fromEntries(read(join(pdfium, "VERSION")).split("\n").map((l) => l.split("=")));
components.push({
  name: "PDFium",
  version: `${pdfiumVersion.MAJOR}.${pdfiumVersion.MINOR}.${pdfiumVersion.BUILD}.${pdfiumVersion.PATCH}`,
  license: "BSD-3-Clause AND Apache-2.0 (with third-party notices)",
  kind: "Native library",
  url: "https://pdfium.googlesource.com/pdfium",
  note: "Binary build from github.com/bblanchon/pdfium-binaries; loaded at run time.",
  texts: [read(join(pdfium, "LICENSE")), ...readdirSync(join(pdfium, "licenses")).sort().map((f) => `--- ${f} ---\n${read(join(pdfium, "licenses", f))}`)],
});

// ---- The face detector model, built into the app (run on the CPU by tract, a Rust crate above).
components.push({
  name: "YuNet face detection model (face_detection_yunet_2023mar)",
  version: "2023mar",
  license: "MIT",
  kind: "Model",
  url: "https://github.com/opencv/opencv_zoo/tree/main/models/face_detection_yunet",
  note: "Finds faces for skin retouching; runs on this computer.",
  texts: [read(join(tauriDir, "models", "YUNET_LICENSE.txt"))],
});

// ---- The sample photo offered on the welcome screen.
components.push({
  name: "Sample photo: Lake Khövsgöl, Mongolia, by Bernard Gagnon",
  version: "2023-06-27",
  license: "CC0-1.0",
  kind: "Photo",
  url: "https://commons.wikimedia.org/wiki/File:Lake_Kh%C3%B6vsg%C3%B6l,_Mongolia.jpg",
  note: "Resized for Pictotoy; no other changes.",
  texts: [read(join(vendor, "lake-khovsgol.txt"))],
});

// ---- The AI upscaler (a separate program) and its models.
components.push(
  {
    name: "Real-ESRGAN ncnn Vulkan",
    version: "0.2.5.0",
    license: "MIT",
    kind: "Upscaler",
    url: "https://github.com/xinntao/Real-ESRGAN-ncnn-vulkan",
    note: "Runs as a separate program.",
    texts: [read(join(vendor, "realesrgan-ncnn-vulkan.txt"))],
  },
  {
    name: "Real-ESRGAN models (realesrgan-x4plus, realesrgan-x4plus-anime)",
    version: "0.2.5.0",
    license: "BSD-3-Clause",
    kind: "Upscaler",
    url: "https://github.com/xinntao/Real-ESRGAN",
    texts: [read(join(vendor, "realesrgan-models.txt"))],
  },
  {
    name: "ncnn",
    version: "",
    license: "BSD-3-Clause (with zlib and other notices)",
    kind: "Upscaler",
    url: "https://github.com/Tencent/ncnn",
    note: "Built into the upscaler program.",
    texts: [read(join(vendor, "ncnn.txt"))],
  },
);
if (windows)
  components.push({
    name: "Microsoft Visual C++ runtime (msvcp140, vcruntime140, vcruntime140_1, vcomp140)",
    version: "",
    license: "Microsoft Visual Studio redistributable",
    kind: "Runtime",
    url: "https://learn.microsoft.com/cpp/windows/redistributing-visual-cpp-files",
    texts: [read(join(vendor, "msvc-runtime.txt"))],
  });

// ---- No GPL: every alternative of a license expression being GPL means it can't ship.
for (const c of components) {
  const alternatives = c.license.split(/\s+OR\s+|\//);
  if (alternatives.every((a) => /\b(A|)GPL/.test(a) && !/LGPL/.test(a))) throw new Error(`${c.name} is ${c.license}`);
}

// ---- Write: identical texts are stored once.
components.sort((a, b) => a.kind.localeCompare(b.kind) || a.name.localeCompare(b.name, "en", { sensitivity: "base" }) || a.version.localeCompare(b.version));
const texts = [];
const index = new Map();
const out = components.map(({ texts: own, ...c }) => ({
  ...c,
  texts: own.map((t) => {
    if (!index.has(t)) {
      index.set(t, texts.length);
      texts.push(t);
    }
    return index.get(t);
  }),
}));
mkdirSync(join(root, "src", "generated"), { recursive: true });
writeFileSync(join(root, "src", "generated", "licenses.json"), JSON.stringify({ target, components: out, texts }));
const rule = "=".repeat(78);
const txt = [
  "Pictotoy third-party notices",
  "",
  "Pictotoy includes the following third-party software. Each is listed with its license,",
  "followed by the license texts.",
  "",
  ...out.map((c) => `- ${c.name} ${c.version} (${c.kind}): ${c.license}${c.url ? ` <${c.url}>` : ""}${c.note ? `\n  ${c.note}` : ""}`),
  "",
  rule,
  "Source code of the LGPL and CDDL components",
  rule,
  "",
  "libheif and libde265 (LGPL-3.0-or-later) and LibRaw (CDDL-1.0) are shipped as separate",
  "libraries (DLLs) that Pictotoy loads at run time. You may replace them with your own builds",
  "of a compatible version. Their complete source code is the upstream release below with the",
  "vcpkg build patches applied:",
  "",
  ...out.filter((c) => c.sources).flatMap((c) => [`${c.name} ${c.version}`, ...c.sources.map((s) => `  ${s.label}: ${s.url}`), ""]),
  "Pictotoy's own source code is under the MIT License; see LICENSE.txt.",
  "",
  ...texts.flatMap((text, i) => {
    const users = out.filter((c) => c.texts.includes(i)).map((c) => `${c.name} ${c.version}`.trim());
    return [rule, `Used by: ${users.join(", ")}`, rule, "", text, ""];
  }),
].join("\n");
writeFileSync(join(tauriDir, "licenses", "THIRD_PARTY_NOTICES.txt"), txt + "\n");
console.log(`${out.length} components, ${texts.length} distinct license texts (${target})`);
