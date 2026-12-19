/**
 * Reads a `git describe --tags --dirty` string as About shows it, like the desktop's
 * `version_label` (desktop/src/workspace/about.rs): `v0.4.2` is `0.4.2`, a build past the
 * tag, `v0.4.2-5-g7d06b2df`, is `0.4.2 (dev, 7d06b2df)`, and `-dirty` adds `modified`.
 */
export function versionLabel(described: string): string {
	const dirty = described.endsWith('-dirty');
	const clean = dirty ? described.slice(0, -'-dirty'.length) : described;
	// `<tag>-<commits ahead>-g<hash>`; the tag itself may contain dashes.
	const pastTag = /^(.*)-(\d*)-g([^-]*)$/.exec(clean);
	if (pastTag) {
		const [, tag, , hash] = pastTag;
		return `${withoutV(tag)} (dev, ${hash}${dirty ? ', modified' : ''})`;
	}
	return dirty ? `${withoutV(clean)} (modified)` : withoutV(clean);
}

function withoutV(tag: string): string {
	return tag.replace(/^v+/, '');
}
