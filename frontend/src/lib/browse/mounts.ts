/** Which mount a path is on, as the server decides it. */

export interface Mount {
	name: string;
	readOnly: boolean;
}

/** The mount `path` is on: of the mounts it is inside, the one with the longest name. */
export function mountOf<T extends Mount>(roots: readonly T[], path: string): T | undefined {
	let found: T | undefined;
	for (const root of roots)
		if (
			(path === root.name || path.startsWith(`${root.name}/`)) &&
			root.name.length > (found?.name.length ?? -1)
		)
			found = root;
	return found;
}
