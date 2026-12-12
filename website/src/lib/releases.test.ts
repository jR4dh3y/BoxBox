import { test } from "node:test";
import assert from "node:assert/strict";
import { parseRelease } from "./releases";
const prefix = "https://github.com/jR4dh3y/BoxBox/releases/download/v0.3.2/";
const name = "boxbox-desktop-v0.3.2-linux-amd64.tar.gz";

test("older server-only releases cannot advertise a desktop download", () => {
  assert.equal(
    parseRelease({ tag_name: "v0.3.1", name: "Security update", assets: [] })
      ?.desktop,
    null,
  );
});
test("published desktop and checksums use exact assets from the same version", () => {
  const release = parseRelease({
    tag_name: "v0.3.2",
    assets: [
      { name, browser_download_url: prefix + name, size: 200000000 },
      { name: "SHA256SUMS", browser_download_url: prefix + "SHA256SUMS" },
    ],
  });
  assert.equal(release?.desktop?.url, prefix + name);
  assert.equal(release?.checksumsUrl, prefix + "SHA256SUMS");
});
test("malformed releases and off-origin asset URLs are rejected", () => {
  assert.equal(parseRelease(null), null);
  assert.equal(parseRelease({ tag_name: "../../unsafe" }), null);
  assert.equal(
    parseRelease({
      tag_name: "v0.3.2",
      assets: [
        { name, browser_download_url: "https://example.test/" + name, size: 1 },
      ],
    })?.desktop,
    null,
  );
  assert.equal(
    parseRelease({
      tag_name: "v0.3.2",
      assets: [{ name, browser_download_url: prefix + name, size: -1 }],
    })?.desktop,
    null,
  );
});

test("Windows downloads require an exact asset from the current release", () => {
  const name = "boxbox-desktop-v0.3.2-windows-amd64.zip";
  const asset = { name, browser_download_url: prefix + name, size: 42 };
  const parse = (assets: unknown[]) =>
    parseRelease({ tag_name: "v0.3.2", assets })?.windowsDesktop;
  assert.deepEqual(parse([asset]), { fileName: name, url: prefix + name, size: 42 });
  assert.equal(parse([]), null);
  assert.equal(parse([{ ...asset, browser_download_url: asset.browser_download_url.replace("/v0.3.2/", "/v0.3.1/") }]), null);
});

test("published AppImages, Debian packages, and RPMs are discovered for both architectures", () => {
  const tag = "v0.4.2";
  const downloadRoot = prefix.replace("v0.3.2", tag);
  const packages = {
    appImageX64: "x86_64.AppImage",
    appImageArm64: "aarch64.AppImage",
    debX64: "amd64.deb",
    debArm64: "arm64.deb",
    rpmX64: "x86_64.rpm",
    rpmArm64: "aarch64.rpm",
  };
  const downloads = Object.entries(packages).map(([key, suffix]) => {
    const fileName = `boxbox-desktop-${tag}-${suffix}`;
    return { key, fileName, url: downloadRoot + fileName, size: 42 };
  });
  const assets = downloads.map(({ fileName, url, size }) => ({
    name: fileName, browser_download_url: url, size,
  }));
  const parse = (assets: unknown[]) => parseRelease({ tag_name: tag, assets })?.linuxPackages;

  assert.deepEqual(parse(assets), Object.fromEntries(
    downloads.map(({ key, ...download }) => [key, { ...download, checksumUrl: null }]),
  ));
  assert.deepEqual(parse([]), {});
  assert.deepEqual(parse(assets.map(asset => ({
    ...asset, browser_download_url: asset.browser_download_url + "?unexpected",
  }))), {});
  assert.deepEqual(parse(assets.map(asset => ({ ...asset, size: 0 }))), {});
});


test("Linux checksums require a matching package and exact release URL", () => {
  const tag = "v0.4.2";
  const root = prefix.replace("v0.3.2", tag);
  const fileName = `boxbox-desktop-${tag}-amd64.deb`;
  const packageAsset = { name: fileName, browser_download_url: root + fileName, size: 42 };
  const checksum = { name: `${fileName}.sha256`, browser_download_url: `${root}${fileName}.sha256` };
  const parse = (assets: unknown[]) => parseRelease({ tag_name: tag, assets })?.linuxPackages.debX64;
  assert.equal(parse([packageAsset, checksum])?.checksumUrl, checksum.browser_download_url);
  assert.equal(parse([packageAsset])?.checksumUrl, null);
  assert.equal(parse([packageAsset, { ...checksum, browser_download_url: checksum.browser_download_url + "?unexpected" }])?.checksumUrl, null);
  assert.equal(parse([checksum]), undefined);
});
