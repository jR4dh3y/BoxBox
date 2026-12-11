export const boxBoxRepository = "https://github.com/jR4dh3y/BoxBox";

export const linuxPackages = {
  appImageX64: { label: "AppImage x86_64", suffix: "x86_64.AppImage" },
  appImageArm64: { label: "AppImage ARM64", suffix: "aarch64.AppImage" },
  debX64: { label: ".deb amd64", suffix: "amd64.deb" },
  debArm64: { label: ".deb ARM64", suffix: "arm64.deb" },
  rpmX64: { label: ".rpm x86_64", suffix: "x86_64.rpm" },
  rpmArm64: { label: ".rpm ARM64", suffix: "aarch64.rpm" },
};

export function isReleaseTag(value: unknown): value is string {
  return typeof value === "string" && /^v\d+\.\d+\.\d+(?:-[A-Za-z0-9.-]+)?$/.test(value);
}

export function isRecord(value: unknown): value is Record<string, unknown> {
  return typeof value === "object" && value !== null && !Array.isArray(value);
}

export function desktopFilename(tag: string, suffix: string): string {
  return `boxbox-desktop-${tag}-${suffix}`;
}

export function releaseAssetUrl(tag: string, filename: string): string {
  return `${boxBoxRepository}/releases/download/${tag}/${filename}`;
}
