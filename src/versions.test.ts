import { describe, expect, it } from "vitest";
import type { FormatEntry } from "./ipc";
import { VERSION_TEMPLATES, addVersion, cleanSuffix, describeVersion, makeVersion, uniqueSuffix, versionFileName } from "./versions";

const format = (id: string, name: string, ext: string, lossy: boolean, write = true) =>
  ({ id, name, extensions: [ext], write, defaultLossless: !lossy, lossy, lossless: true, defaultQuality: 85 }) as unknown as FormatEntry;
const formats = [format("png", "PNG", "png", false), format("jpeg", "JPEG", "jpg", true), format("webp", "WebP", "webp", true), format("heic", "HEIC", "heic", true, false)];

describe("more versions of each photo", () => {
  it("makes a version with the format's usual compression, if this build writes it", () => {
    expect(makeVersion(formats, "png")).toMatchObject({ format: "png", lossless: true, quality: null, maxEdge: null, aspect: null, fill: null });
    expect(makeVersion(formats, "jpeg", { maxEdge: 1080 })).toMatchObject({ lossless: false, maxEdge: 1080 });
    expect(makeVersion(formats, "heic")).toBeNull();
  });

  it("falls back when WebP can't be written", () => {
    const web = VERSION_TEMPLATES.find((t) => t.id === "web")!;
    expect(web.make(formats)?.format).toBe("webp");
    expect(web.make(formats.filter((f) => f.id !== "webp"))?.format).toBe("jpeg");
    expect(VERSION_TEMPLATES.find((t) => t.id === "story")!.make(formats)).toMatchObject({ aspect: [9, 16], fill: { mode: "blur" } });
  });

  it("keeps every file name its own", () => {
    expect(uniqueSuffix("web", [])).toBe("web");
    expect(uniqueSuffix("web", ["web", "WEB-2"])).toBe("web-3");
    expect(uniqueSuffix("  ", [])).toBe("copy");
    expect(cleanSuffix(" my story/../x.jpg ")).toBe("my-storyxjpg");
    const two = addVersion(addVersion([], makeVersion(formats, "jpeg", { suffix: "web" })!), makeVersion(formats, "webp", { suffix: "web" })!);
    expect(two.map((v) => v.suffix)).toEqual(["web", "web-2"]);
  });

  it("says what each version is and what it's called", () => {
    const story = VERSION_TEMPLATES.find((t) => t.id === "story")!.make(formats)!;
    expect(describeVersion(story, formats)).toBe("JPEG · 1920 px · 9:16, blurred around");
    expect(describeVersion(makeVersion(formats, "png")!, formats)).toBe("PNG · full size");
    expect(versionFileName("lake", story, formats)).toBe("lake-story.jpg");
    expect(versionFileName("lake", { ...story, suffix: "" }, formats)).toBe("lake-jpg.jpg");
  });
});
