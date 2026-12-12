import { mkdirSync, realpathSync, writeFileSync } from "node:fs";
import path from "node:path";
import { describe, expect, it } from "vitest";

import { tempDir } from "../../../core/testing/tmp.js";
import { attachmentsFromPaths, parsePickerOutput, pickerCommand, WINDOWS_FOLDER_PLACEHOLDER } from "../filepicker.js";
import { addPaths, mediaPaths, pathLabel, promptWithPaths, quotePath } from "../pathattachments.js";

describe("picked recordings and videos", () => {
  it("also go out as attachments, while images, other files and folders stay paths the agent reads", () => {
    const items = [
      { path: "/m/call.MP3", kind: "file" as const, label: " 📄 call.MP3 " },
      { path: "/m/demo.mov", kind: "file" as const, label: " 📄 demo.mov " },
      { path: "/m/shot.png", kind: "file" as const, label: " 📄 shot.png " },
      { path: "/m/notes.md", kind: "file" as const, label: " 📄 notes.md " },
      { path: "/m/clips.mp4", kind: "folder" as const, label: " 📁 clips.mp4 " },
    ];
    expect(mediaPaths(items)).toEqual(["/m/call.MP3", "/m/demo.mov"]);
  });
});

describe("paths in the prompt", () => {
  it("quotes a path with a space or a quote and leaves a plain one alone", () => {
    expect(quotePath("/Users/me/notes.txt")).toBe("/Users/me/notes.txt");
    expect(quotePath("/Users/me/My Docs/a.txt")).toBe('"/Users/me/My Docs/a.txt"');
    expect(quotePath('/tmp/say "hi".txt')).toBe('"/tmp/say \\"hi\\".txt"');
    expect(quotePath("C:\\Users\\me\\My Docs")).toBe('"C:\\Users\\me\\My Docs"');
  });

  it("puts each path where its chip stands in the draft, the longer label first", () => {
    expect(promptWithPaths("look", [])).toBe("look");
    const items = addPaths(
      [],
      [
        { path: "/a/b c.txt", kind: "file" },
        { path: "/a/src", kind: "folder" },
        { path: "/z/b c.txt", kind: "file" },
      ],
    );
    expect(items.map((item) => item.label)).toEqual([" 📄 b c.txt ", " 📁 src ", " 📄 b c.txt (2) "]);
    expect(promptWithPaths("Compare  📄 b c.txt (2)  with  📄 b c.txt  in  📁 src ", items)).toBe("Compare [📄 b c.txt (2)](</z/b c.txt>) with [📄 b c.txt](</a/b c.txt>) in [📁 src](/a/src)");
  });

  it("links the chip, not identical text typed earlier in the draft", () => {
    const items = addPaths([], [{ path: "/tmp/a.py", kind: "file" }]);
    // The chip the dialog attached reads last (the cursor was at the end);
    // the typed lookalike first. The link belongs on the chip.
    expect(promptWithPaths("see 📄 a.py for details, also 📄 a.py", items)).toBe(
      "see 📄 a.py for details, also [📄 a.py](/tmp/a.py)",
    );
    expect(promptWithPaths("see  📄 a.py  for details, also  📄 a.py ", items)).toBe(
      "see  📄 a.py  for details, also [📄 a.py](/tmp/a.py)",
    );
  });

  it("still finds a chip at the very start or end of a trimmed draft, where its padding is gone", () => {
    const items = addPaths([], [{ path: "/a/binaural.py", kind: "file" }, { path: "/a/out2", kind: "folder" }]);
    expect(promptWithPaths("📄 binaural.py  - just testing", items)).toBe("[📄 binaural.py](/a/binaural.py)  - just testing");
    expect(promptWithPaths("look at  📁 out2", items)).toBe("look at  [📁 out2](/a/out2)");
  });

  it("does not attach a path twice", () => {
    const first = addPaths([], [{ path: "/a", kind: "folder" }]);
    expect(addPaths(first, [{ path: "/a", kind: "folder" }, { path: "/b", kind: "file" }, { path: "/b", kind: "file" }]).map((item) => item.path)).toEqual(["/a", "/b"]);
  });

  it("names a chip by the last segment, and a root by itself", () => {
    expect(pathLabel({ path: path.join("x", "y", "report.pdf") })).toBe("report.pdf");
    expect(pathLabel({ path: path.parse(process.cwd()).root })).toBe(path.parse(process.cwd()).root);
  });
});

describe("the OS file dialog", () => {
  it("is opened with argv on every platform, the prompt as an argument and never inside a shell string", () => {
    const mac = pickerCommand("darwin", "Pick; rm -rf /")!;
    expect(mac.command).toBe("osascript");
    expect(mac.args.at(-1)).toBe("Pick; rm -rf /");
    // One panel for files and folders together.
    expect(mac.args.join("\n")).toContain("canChooseFiles = true");
    expect(mac.args.join("\n")).toContain("canChooseDirectories = true");

    const windows = pickerCommand("win32", "x")!;
    expect(windows.command).toBe("powershell.exe");
    expect(windows.args.join("\n")).toContain("OpenFileDialog");
    expect(windows.args.join("\n")).toContain("Multiselect = $true");

    expect(pickerCommand("linux", "x")!.command).toBe("zenity");
  });

  it("takes Open on the Windows placeholder name as the folder the dialog was in", async () => {
    const dir = realpathSync.native(tempDir("moxen-pick-"));
    expect(await attachmentsFromPaths([path.join(dir, WINDOWS_FOLDER_PLACEHOLDER)])).toEqual([{ path: dir, kind: "folder" }]);
  });

  it("reads one path per line, without blank lines or the trailing separator a folder comes with", () => {
    expect(parsePickerOutput("/Users/me/a.txt\n/Users/me/My Docs/\n\n")).toEqual(["/Users/me/a.txt", "/Users/me/My Docs"]);
    expect(parsePickerOutput("C:\\Users\\me\\a.txt\r\nD:\\\r\n")).toEqual(["C:\\Users\\me\\a.txt", "D:\\"]);
    expect(parsePickerOutput("/")).toEqual(["/"]);
  });

  it("attaches what exists, telling a folder from a file by the disk, and drops what is gone", async () => {
    const dir = realpathSync.native(tempDir("moxen-pick-"));
    const file = path.join(dir, "my notes.txt");
    const folder = path.join(dir, "src");
    writeFileSync(file, "x");
    mkdirSync(folder);
    expect(await attachmentsFromPaths([file, folder, path.join(dir, "gone.txt")])).toEqual([
      { path: file, kind: "file" },
      { path: folder, kind: "folder" },
    ]);
  });
});
