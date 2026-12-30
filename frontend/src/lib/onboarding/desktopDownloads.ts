/**
 * Where "Download BoxBox for Windows" and "for Linux" go: the desktop app of the release the
 * server was built from, so the two match, or the latest release for a dev or unknown build.
 * The release workflow makes a release public only with both files attached, and tags its server
 * image after that, so a release server never links a file that is not there yet.
 */
import { describedVersion } from '#lib/settings/versionLabel.js';

export interface DesktopDownloads {
	windows: string;
	linux: string;
	/** Every file of that release, for other computers or when a download does not start. */
	release: string;
}

const RELEASES = 'https://github.com/jR4dh3y/BoxBox/releases';

/**
 * The file each button downloads, as the release workflows name it after `boxbox-desktop-<tag>-`.
 * The AppImage runs on any Linux without installing; the archive and the AUR package need a
 * terminal, and a .deb or .rpm suits only one family of distributions.
 */
const PACKAGES: Record<'windows' | 'linux', string> = {
	windows: 'windows-amd64.zip',
	linux: 'x86_64.AppImage'
};

// The tags the release workflows publish packages for; appimages.yml checks the same pattern.
const RELEASE_TAG = /^v\d+\.\d+\.\d+(?:-[A-Za-z0-9.-]+)?$/;

/** `serverVersion` is the server's `git describe` output, or null when it is not known. */
export function desktopDownloads(serverVersion: string | null): DesktopDownloads {
	const tag = serverVersion === null ? null : releaseTag(serverVersion);
	// Each release also carries a copy without the version, which `latest/download` finds.
	const file = (platform: keyof typeof PACKAGES): string =>
		tag === null
			? `${RELEASES}/latest/download/boxbox-desktop-${PACKAGES[platform]}`
			: `${RELEASES}/download/${tag}/boxbox-desktop-${tag}-${PACKAGES[platform]}`;
	return {
		windows: file('windows'),
		linux: file('linux'),
		release: tag === null ? `${RELEASES}/latest` : `${RELEASES}/tag/${tag}`
	};
}

/** The release a build was made from. A build past it, or of no release, has none. */
function releaseTag(serverVersion: string): string | null {
	const { tag, commit } = describedVersion(serverVersion);
	return commit === null && RELEASE_TAG.test(tag) ? tag : null;
}
