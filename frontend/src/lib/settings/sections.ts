export type SettingsSection =
	'general' | 'appearance' | 'search' | 'links' | 'account' | 'connections' | 'about';

export interface SettingsSectionEntry {
	id: SettingsSection;
	label: string;
}

/**
 * The local desktop has no sign-in or pairing, so Account belongs to the server web UI.
 * Connections manage saved deployments, which only the desktop host holds. Search sets up
 * the server's indexed folders, which only its owners choose.
 */
export function settingsSections(localDesktop: boolean, owner = false): SettingsSectionEntry[] {
	const search: SettingsSectionEntry = { id: 'search', label: 'Search' };
	return [
		{ id: 'general', label: 'General' },
		{ id: 'appearance', label: 'Appearance' },
		...(owner && !localDesktop ? [search] : []),
		{ id: 'links', label: 'Shared links' },
		localDesktop
			? { id: 'connections', label: 'Connections' }
			: { id: 'account', label: 'Account' },
		{ id: 'about', label: 'About' }
	];
}

/** A request for a section this runtime does not show opens General instead of an orphan panel. */
export function initialSettingsSection(
	sections: readonly SettingsSectionEntry[],
	requested: SettingsSection
): SettingsSection {
	return sections.some((section) => section.id === requested) ? requested : 'general';
}
