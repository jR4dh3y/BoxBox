/** A `git describe --tags --dirty` string, read. */
export interface DescribedVersion {
	/** The nearest tag, as written, such as `v0.4.2`, or the whole string when there is none. */
	tag: string;
	/** The build's commit when it is past the tag. */
	commit: string | null;
	/** Built with uncommitted changes. */
	dirty: boolean;
}

export function describedVersion(described: string): DescribedVersion {
	const dirty = described.endsWith('-dirty');
	const clean = dirty ? described.slice(0, -'-dirty'.length) : described;
	// `<tag>-<commits ahead>-g<hash>`; the tag itself may contain dashes.
	const pastTag = /^(.*)-(\d*)-g([^-]*)$/.exec(clean);
	if (!pastTag) return { tag: clean, commit: null, dirty };
	const [, tag, , commit] = pastTag;
	return { tag, commit, dirty };
}

/**
 * Reads a `git describe --tags --dirty` string as About shows it, like the desktop's
 * `version_label` (desktop/src/workspace/about.rs): `v0.4.2` is `0.4.2`, a build past the
 * tag, `v0.4.2-5-g7d06b2df`, is `0.4.2 (dev, 7d06b2df)`, and `-dirty` adds `modified`.
 */
export function versionLabel(described: string): string {
	const { tag, commit, dirty } = describedVersion(described);
	if (commit !== null) return `${withoutV(tag)} (dev, ${commit}${dirty ? ', modified' : ''})`;
	return dirty ? `${withoutV(tag)} (modified)` : withoutV(tag);
}

function withoutV(tag: string): string {
	return tag.replace(/^v+/, '');
}
