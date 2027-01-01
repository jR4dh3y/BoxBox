/**
 * People, identity, sessions, invitations, My access, and direct sharing API client.
 */

import { apiRequest, setAccessToken } from './client';
import { array, boolean, nonEmptyString, optionalString, record, string } from './parse';

export type UserRole = 'owner' | 'member';
export type ConfigSource = 'gui' | 'yaml' | 'env' | 'setup';
export type GrantLevel = 'view' | 'edit';
export type InviteStatus = 'pending' | 'redeemed' | 'revoked' | 'expired' | 'replaced';

export interface GrantCapabilities {
	view: boolean;
	download: boolean;
	upload: boolean;
	edit: boolean;
	delete: boolean;
	manage: boolean;
}

export interface FolderGrant {
	id: string;
	path: string;
	level: GrantLevel;
	capabilities: GrantCapabilities;
	source: string;
	grantedBy?: string;
	createdAt: string;
	updatedAt: string;
}

export interface GrantInput {
	path: string;
	level: GrantLevel;
	capabilities?: GrantCapabilities;
}

export interface InviteSummary {
	id: string;
	username?: string;
	displayName: string;
	role: UserRole;
	grants: FolderGrant[];
	createdBy: string;
	createdAt: string;
	expiresAt: string;
	status: InviteStatus;
}

export interface CreatedInvite {
	invite: InviteSummary;
	token: string;
	path: string;
}

export interface InvitePreview {
	serverName: string;
	displayName?: string;
	username?: string;
	role?: UserRole;
	grants?: FolderGrant[];
	expiresAt?: string;
	status: InviteStatus;
	usable: boolean;
	message?: string;
}

export interface PersonSummary {
	username: string;
	displayName: string;
	role: UserRole;
	source: ConfigSource;
	roleSource: ConfigSource;
	locked: boolean;
	configHint?: string;
	conflict?: string;
	hasPassword: boolean;
	ssoOnly: boolean;
	nasMapped: boolean;
	avatar?: string;
	grants: FolderGrant[];
	pendingInvite?: InviteSummary;
	createdAt?: string;
}

export interface OwnerMigrationStatus {
	required: boolean;
	ambiguous: boolean;
	verifiedOwner?: string;
	candidates?: string[];
	reason?: string;
}

export interface AccountMe {
	username: string;
	displayName: string;
	avatar?: string;
	role: UserRole;
	serverName: string;
	sessionId?: string;
	clientId?: string;
	authKind: 'session' | 'client' | 'dev';
	isDevelopment: boolean;
	ownerMigration: OwnerMigrationStatus;
}

export interface SessionInfo {
	sessionId: string;
	deviceLabel: string;
	authMethod: string;
	createdAt: string;
	lastActivityAt: string;
	expiresAt: string;
	isCurrent: boolean;
}

export interface PairedDeviceInfo {
	clientId: string;
	clientName: string;
	username: string;
	createdAt: string;
	lastActivityAt?: string;
	expiresAt: string;
}

export interface SessionsResponse {
	sessions: SessionInfo[];
	pairedDevices: PairedDeviceInfo[];
}

export interface EffectiveAccessEntry {
	path: string;
	mountName: string;
	name: string;
	isDir: boolean;
	level: GrantLevel;
	capabilities: GrantCapabilities;
	source: string;
	grantedBy?: string;
	available: boolean;
	readOnlyReason?: string;
}

export interface DirectShareRecord {
	id: string;
	path: string;
	name: string;
	isDir: boolean;
	recipient: string;
	grantedBy: string;
	level: GrantLevel;
	capabilities: GrantCapabilities;
	available: boolean;
	createdAt: string;
	updatedAt: string;
}

export interface ShareRecipientOption {
	username: string;
	displayName: string;
	role: UserRole;
}

export interface GrantValidationIssue {
	path: string;
	code: string;
	reason: string;
}

export interface GrantDiff {
	removed: FolderGrant[];
	reduced: FolderGrant[];
	added: FolderGrant[];
}

export interface ConfigConflict {
	kind: 'user' | 'mount' | 'owner';
	key: string;
	sources: string[];
	winner: string;
	message: string;
}

export interface NASMapping {
	username: string;
	role: UserRole;
}

export interface PeopleOverviewResponse {
	unprovisionedNas: NASMapping[];
	people: PersonSummary[];
	invites: InviteSummary[];
	ownerMigration: OwnerMigrationStatus;
	conflicts: ConfigConflict[];
}

export function capabilitiesForLevel(level: GrantLevel): GrantCapabilities {
	if (level === 'edit') {
		return { view: true, download: true, upload: true, edit: true, delete: true, manage: true };
	}
	return { view: true, download: true, upload: false, edit: false, delete: false, manage: false };
}

export function fetchMe(signal?: AbortSignal): Promise<AccountMe> {
	return apiRequest<AccountMe>('/auth/me', { signal });
}

export async function fetchSessions(signal?: AbortSignal): Promise<SessionsResponse> {
	const raw = await apiRequest<SessionsResponse>('/auth/sessions', { signal });
	return {
		sessions: Array.isArray(raw.sessions) ? raw.sessions : [],
		pairedDevices: Array.isArray(raw.pairedDevices) ? raw.pairedDevices : []
	};
}

export function revokeSession(sessionId: string): Promise<void> {
	return apiRequest<void>(`/auth/sessions/${encodeURIComponent(sessionId)}`, { method: 'DELETE' });
}

export async function listPeople(signal?: AbortSignal): Promise<PeopleOverviewResponse> {
	const raw = await apiRequest<PeopleOverviewResponse>('/people', { signal });
	return {
		...raw,
		unprovisionedNas: Array.isArray(raw.unprovisionedNas) ? raw.unprovisionedNas : [],
		people: Array.isArray(raw.people)
			? raw.people.map((p) => ({ ...p, grants: Array.isArray(p.grants) ? p.grants : [] }))
			: [],
		invites: Array.isArray(raw.invites) ? raw.invites : [],
		conflicts: Array.isArray(raw.conflicts) ? raw.conflicts : []
	};
}

export function migrateLegacyOwner(
	username?: string
): Promise<{ ownerMigration: OwnerMigrationStatus }> {
	return apiRequest<{ ownerMigration: OwnerMigrationStatus }>('/people/migrate-owner', {
		method: 'POST',
		body: username ? { username } : {}
	});
}

export function validateGrants(
	grants: GrantInput[]
): Promise<{ valid: boolean; grants: FolderGrant[]; issues: GrantValidationIssue[] }> {
	return apiRequest<{ valid: boolean; grants: FolderGrant[]; issues: GrantValidationIssue[] }>(
		'/people/validate-grants',
		{ method: 'POST', body: { grants } }
	);
}

export function createPerson(input: {
	username: string;
	displayName: string;
	password: string;
	confirm: string;
	role: UserRole;
	grants: GrantInput[];
}): Promise<{ person: PersonSummary }> {
	return apiRequest<{ person: PersonSummary }>('/people', { method: 'POST', body: input });
}

export function updatePerson(
	username: string,
	input: { displayName: string; role: UserRole; grants: GrantInput[] }
): Promise<{ person: PersonSummary; diff: GrantDiff }> {
	return apiRequest<{ person: PersonSummary; diff: GrantDiff }>(
		`/people/${encodeURIComponent(username)}`,
		{ method: 'PATCH', body: input }
	);
}

export function deletePerson(username: string): Promise<void> {
	return apiRequest<void>(`/people/${encodeURIComponent(username)}`, { method: 'DELETE' });
}

export function createInvite(input: {
	username?: string;
	displayName: string;
	role: UserRole;
	grants: GrantInput[];
	expiresInHours: number;
	replaceId?: string;
}): Promise<CreatedInvite> {
	return apiRequest<CreatedInvite>('/people/invites', { method: 'POST', body: input });
}

export function revokeInvite(inviteId: string): Promise<void> {
	return apiRequest<void>(`/people/invites/${encodeURIComponent(inviteId)}`, { method: 'DELETE' });
}

export function inspectInvite(token: string, signal?: AbortSignal): Promise<InvitePreview> {
	return apiRequest<InvitePreview>(`/invites/${encodeURIComponent(token)}`, {
		skipAuth: true,
		signal
	});
}

export async function redeemInvite(
	token: string,
	input: {
		username: string;
		password: string;
		confirm: string;
		displayName?: string;
		avatar?: string;
	}
): Promise<{ accessToken?: string; expiresAt?: string; person?: PersonSummary }> {
	const resp = await apiRequest<{
		accessToken?: string;
		expiresAt?: string;
		person?: PersonSummary;
	}>(`/invites/${encodeURIComponent(token)}/redeem`, {
		method: 'POST',
		body: input,
		skipAuth: true
	});
	if (resp.accessToken) {
		setAccessToken(resp.accessToken);
	}
	return resp;
}

export async function listMyAccess(
	signal?: AbortSignal
): Promise<{ username: string; role: UserRole; entries: EffectiveAccessEntry[] }> {
	const raw = record(await apiRequest('/people/my-access', { signal }), 'access');
	if (raw.role !== 'owner' && raw.role !== 'member') throw new Error('Invalid account role');
	return {
		username: string(raw.username, 'username'),
		role: raw.role,
		entries: array(raw.entries, 'access entries').map((value) => {
			const entry = record(value, 'access entry');
			const caps = record(entry.capabilities, 'capabilities');
			if (entry.level !== 'view' && entry.level !== 'edit') throw new Error('Invalid grant level');
			return {
				path: nonEmptyString(entry.path, 'grant path'),
				name: string(entry.name, 'name'),
				mountName: string(entry.mountName, 'mount name'),
				level: entry.level,
				isDir: boolean(entry.isDir, 'directory'),
				available: boolean(entry.available, 'availability'),
				source: string(entry.source, 'source'),
				grantedBy: optionalString(entry.grantedBy, 'granted by'),
				readOnlyReason: optionalString(entry.readOnlyReason, 'read-only reason'),
				capabilities: {
					view: boolean(caps.view, 'view'),
					download: boolean(caps.download, 'download'),
					upload: boolean(caps.upload, 'upload'),
					edit: boolean(caps.edit, 'edit'),
					delete: boolean(caps.delete, 'delete'),
					manage: boolean(caps.manage, 'manage')
				}
			};
		})
	};
}

export async function listShareRecipients(
	signal?: AbortSignal
): Promise<{ people: ShareRecipientOption[] }> {
	const raw = await apiRequest<{ people: ShareRecipientOption[] }>('/people/recipients', {
		signal
	});
	return {
		people: Array.isArray(raw.people) ? raw.people : []
	};
}

export async function listSharedWithMe(
	signal?: AbortSignal
): Promise<{ items: DirectShareRecord[] }> {
	const raw = await apiRequest<{ items: DirectShareRecord[] }>('/shares/with-me', { signal });
	return { items: Array.isArray(raw.items) ? raw.items : [] };
}

export async function listDirectSharesForPath(
	path: string,
	signal?: AbortSignal
): Promise<{ shares: DirectShareRecord[] }> {
	const raw = await apiRequest<{ shares: DirectShareRecord[] }>(
		`/shares/people?path=${encodeURIComponent(path)}`,
		{ signal }
	);
	return { shares: Array.isArray(raw.shares) ? raw.shares : [] };
}

export function shareWithPerson(input: {
	path: string;
	recipient: string;
	level: GrantLevel;
	capabilities?: GrantCapabilities;
}): Promise<{ share: DirectShareRecord }> {
	return apiRequest<{ share: DirectShareRecord }>('/shares/people', {
		method: 'POST',
		body: input
	});
}

export function updateDirectShare(
	id: string,
	input: { level: GrantLevel; capabilities?: GrantCapabilities }
): Promise<{ share: DirectShareRecord }> {
	return apiRequest<{ share: DirectShareRecord }>(`/shares/people/${encodeURIComponent(id)}`, {
		method: 'PATCH',
		body: input
	});
}

export function revokeDirectShare(id: string): Promise<void> {
	return apiRequest<void>(`/shares/people/${encodeURIComponent(id)}`, { method: 'DELETE' });
}
