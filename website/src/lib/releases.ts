import {
boxBoxRepository,
  desktopFilename,
  isRecord,
  isReleaseTag,
  linuxPackages,
  releaseAssetUrl,
} from "./desktop-downloads";

export interface DesktopDownload {
  fileName: string;
  url: string;
  size: number;
}

export interface LinuxDownload extends DesktopDownload {
  checksumUrl: string | null;
}

export interface LatestRelease {
  tagName: string;
  name: string;
  publishedAt: string;
  htmlUrl: string;
  summary: string;
  desktop: DesktopDownload | null;
  windowsDesktop: DesktopDownload | null;
  linuxPackages: Partial<Record<keyof typeof linuxPackages, LinuxDownload>>;
  checksumsUrl: string | null;
}

export const CACHE_TTL_MS = 60 * 60 * 1000;
let cache: { data: LatestRelease; fetchedAt: number } | null = null;

/** A release without the desktop asset must never produce a desktop download link. */
export function parseRelease(payload: unknown): LatestRelease | null {
  if (!isRecord(payload) || !isReleaseTag(payload.tag_name)) return null;
  const tagName = payload.tag_name;
  const assets = Array.isArray(payload.assets)
    ? payload.assets.filter(isRecord)
    : [];
  const asset = (name: string) =>
    assets.find(
      (item) =>
        item.name === name && item.browser_download_url === releaseAssetUrl(tagName, name),
    );
  const desktopAsset = (suffix: string): DesktopDownload | null => {
    const fileName = desktopFilename(tagName, suffix);
    const match = asset(fileName);
    const size = match?.size;
    return typeof size === "number" && Number.isSafeInteger(size) && size > 0
      ? { fileName, url: releaseAssetUrl(tagName, fileName), size }
      : null;
  };
  const body = typeof payload.body === "string" ? payload.body.trim() : "";
  return {
    tagName,
    name:
      typeof payload.name === "string" && payload.name ? payload.name : tagName,
    publishedAt:
      typeof payload.published_at === "string" ? payload.published_at : "",
    htmlUrl: `${boxBoxRepository}/releases/tag/${tagName}`,
    summary: body.split(/\r?\n\r?\n/)[0]?.trim() ?? "",
    desktop: desktopAsset("linux-amd64.tar.gz"),
    windowsDesktop: desktopAsset("windows-amd64.zip"),
    linuxPackages: Object.fromEntries(
      Object.entries(linuxPackages).flatMap(([key, { suffix }]) => {
        const download = desktopAsset(suffix);
        if (!download) return [];
        const checksumName = `${download.fileName}.sha256`;
        const checksumUrl = asset(checksumName) ? releaseAssetUrl(tagName, checksumName) : null;
        return [[key, { ...download, checksumUrl }]];
      }),
    ),
    checksumsUrl: asset("SHA256SUMS") ? releaseAssetUrl(tagName, "SHA256SUMS") : null,
  };
}

/** Keep public release discovery available during transient GitHub failures. */
export async function getLatestRelease(): Promise<LatestRelease | null> {
  const now = Date.now();
  if (cache && now - cache.fetchedAt < CACHE_TTL_MS) return cache.data;
  try {
    const response = await fetch(
      "https://api.github.com/repos/jR4dh3y/BoxBox/releases/latest",
      {
        headers: {
          Accept: "application/vnd.github+json",
          "X-GitHub-Api-Version": "2022-11-28",
          "User-Agent": "BoxBox-website",
        },
        signal: AbortSignal.timeout(10000),
      },
    );
    if (!response.ok) throw new Error("Release lookup failed");
    const data = parseRelease(await response.json());
    if (!data) throw new Error("Invalid release metadata");
    cache = { data, fetchedAt: now };
    return data;
  } catch {
    return cache?.data ?? null;
  }
}
