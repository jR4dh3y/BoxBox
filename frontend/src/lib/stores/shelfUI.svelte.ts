import type * as FileShelf from '#lib/components/FileShelf.svelte';

export const shelfUI: { current: typeof FileShelf | null } = $state({ current: null });
