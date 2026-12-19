import { mountOf, type Mount } from './mounts';

/**
 * Whether links to `targets` can be made in `folder`. The server refuses a link to another mount,
 * because each mount maps to its own real folder. A link to the folder itself or a folder above it
 * would loop, as a move or copy there would.
 */
export function canLinkInto(
	roots: readonly Mount[],
	targets: readonly { path: string }[],
	folder: string
): boolean {
	const mount = mountOf(roots, folder);
	return (
		!!mount &&
		!mount.readOnly &&
		targets.length > 0 &&
		targets.every(
			(target) =>
				mountOf(roots, target.path) === mount &&
				folder !== target.path &&
				!folder.startsWith(`${target.path}/`)
		)
	);
}
