import { cp, mkdir, mkdtemp, readFile, rm, symlink, writeFile } from "node:fs/promises";
import { join, resolve } from "node:path";
import { createHash } from "node:crypto";

// The release tag's source; the packaging tools may come from a newer revision.
const root = resolve(process.env.BOXBOX_SOURCE_ROOT ?? join(import.meta.dir, ".."));
if (
  process.platform !== "linux" ||
  (process.arch !== "x64" && process.arch !== "arm64")
)
  throw new Error("AppImages require a native Linux x64 or ARM64 builder");
const arch = process.arch === "x64" ? "x86_64" : "aarch64";
const version = (await readFile(join(root, "VERSION"), "utf8")).trim();
if (!/^\d+\.\d+\.\d+(?:-[A-Za-z0-9.-]+)?$/.test(version))
  throw new Error("Invalid VERSION");
if (process.env.RELEASE_TAG && process.env.RELEASE_TAG !== `v${version}`)
  throw new Error("Release tag does not match VERSION");
const tool = process.env.APPIMAGETOOL;
if (!tool)
  throw new Error(
    "APPIMAGETOOL must name the verified appimagetool executable",
  );
const runtimeFile = process.env.APPIMAGE_RUNTIME;
if (!runtimeFile)
  throw new Error("APPIMAGE_RUNTIME must name the verified type2 runtime");
const binary = join(root, "desktop/target/release/boxbox-gpui");
const header = Buffer.from(await Bun.file(binary).slice(0, 64).arrayBuffer());
if (
  header.subarray(0, 4).toString() !== "\x7fELF" ||
  header.readUInt16LE(18) !== (process.arch === "x64" ? 62 : 183)
)
  throw new Error("Desktop binary is missing or for another architecture");
const output = join(root, "dist/appimages");
await mkdir(output, { recursive: true });
const stage = await mkdtemp(join(output, ".stage-"));
try {
  const appdir = join(stage, "BoxBox.AppDir");
  await mkdir(join(appdir, "usr/bin"), { recursive: true });
  await cp(binary, join(appdir, "usr/bin/boxbox"));
  await symlink("usr/bin/boxbox", join(appdir, "AppRun"));
  const packaging = join(root, "desktop/packaging");
  // Older tags declare Desktop Entry 1.5, which AppImageHub's validator
  // rejects. The application version belongs in X-AppImage-Version.
  const template = await readFile(
    join(packaging, "dev.radhey.BoxBox.desktop"),
    "utf8",
  );
  const entry = template
    .replace(/^Version=1\.5\r?\n/m, "")
    .replace("@EXEC@", "boxbox")
    .replace("[Desktop Entry]", `[Desktop Entry]\nX-AppImage-Version=${version}`);
  await writeFile(join(appdir, "dev.radhey.BoxBox.desktop"), entry);
  await cp(
    join(packaging, "icons/256.png"),
    join(appdir, "dev.radhey.BoxBox.png"),
  );
  // AppStream metadata, so appimagetool validates it and catalogs such as
  // AppImageHub can read the name, description and screenshots from the image.
  const share = join(appdir, "usr/share");
  await mkdir(join(share, "applications"), { recursive: true });
  await writeFile(join(share, "applications/dev.radhey.BoxBox.desktop"), entry);
  await mkdir(join(share, "metainfo"), { recursive: true });
  // AppStream 0.15 on Ubuntu 22.04 rejects the optional vcs-browser URL.
  const metadata = await readFile(
    join(packaging, "dev.radhey.BoxBox.metainfo.xml"),
    "utf8",
  );
  await writeFile(
    join(share, "metainfo/dev.radhey.BoxBox.appdata.xml"),
    metadata.replace(/^ *<url type="vcs-browser">[^<]*<\/url>\r?\n/m, ""),
  );
  for (const size of [16, 24, 32, 48, 64, 128, 256, 512]) {
    const icons = join(share, `icons/hicolor/${size}x${size}/apps`);
    await mkdir(icons, { recursive: true });
    await cp(
      join(packaging, `icons/${size}.png`),
      join(icons, "dev.radhey.BoxBox.png"),
    );
  }
  const file = `boxbox-desktop-v${version}-${arch}.AppImage`;
  const child = Bun.spawn(
    [
      resolve(tool),
      "--appimage-extract-and-run",
      "--runtime-file",
      resolve(runtimeFile),
      appdir,
      join(output, file),
    ],
    {
      cwd: stage,
      env: { ...process.env, ARCH: arch },
      stdout: "inherit",
      stderr: "inherit",
    },
  );
  if ((await child.exited) !== 0) throw new Error("AppImage packaging failed");
  const hash = createHash("sha256");
  for await (const chunk of Bun.file(join(output, file)).stream())
    hash.update(chunk);
  await writeFile(
    join(output, `${file}.sha256`),
    `${hash.digest("hex")}  ${file}\n`,
  );
} finally {
  await rm(stage, { recursive: true, force: true });
}
