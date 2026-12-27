/**
 * Server storage, atomic rescan, lazy subfolder inspection, Missing a drive? diagnostics,
 * and per-mount Trash policy API client.
 */

import { apiRequest } from './client';
import { array, record, nonEmptyString, optionalByteCount, boolean } from './parse';
import type { ConfigConflict, ConfigSource } from './people';

export type MountStatus = 'available' | 'read_only' | 'permission_denied' | 'unavailable';

export interface TrashPolicy {
	enabled: boolean;
	maxBytes: number;
	retentionDays: number;
}

export interface TrashPolicyPreview {
	mountName: string;
	currentItems: number;
	currentBytes: number;
	evictedItems: number;
	evictedBytes: number;
	remainingItems: number;
	remainingBytes: number;
}

export interface StorageRootInfo {
	name: string;
	path: string;
	kind: string;
	readOnly: boolean;
	autoDiscover: boolean;
	status: MountStatus;
	statusReason?: string;
	checkedAs: string;
	source: ConfigSource;
	locked: boolean;
	configHint?: string;
	conflict?: string;
	trashPolicy: TrashPolicy;
	totalBytes?: number;
	usedBytes?: number;
	freeBytes?: number;
}

export interface StorageSubfolderEntry {
	name: string;
	path: string;
	fullPath: string;
	status: MountStatus;
	statusReason?: string;
	readOnly: boolean;
	hasChildren: boolean;
}

export interface StorageOverview {
	roots: StorageRootInfo[];
	checkedAs: string;
	inContainer: boolean;
	nasEnabled: boolean;
	conflicts: ConfigConflict[];
	lastRescanAt: string;
	rescanVersion: number;
}

export interface StorageRescanResponse {
	overview: StorageOverview;
	added: string[];
	removed: string[];
	updated: string[];
	summary: string;
}

export interface DiagnosticFinding {
	category: 'permissions' | 'container_bind' | 'nested_mount' | 'uncertainty';
	title: string;
	status: 'likely' | 'possible' | 'ok' | 'uncertain';
	summary: string;
	details?: string;
}

export interface MissingDriveDiagnostic {
	expectedPath: string;
	hostPath: string;
	mountName: string;
	checkedAs: string;
	inContainer: boolean;
	pathStatus: MountStatus;
	statusReason?: string;
	findings: DiagnosticFinding[];
	composePreview: string;
	configPreview: string;
	nextSteps: string[];
}

function normalizeOverview(raw: StorageOverview): StorageOverview {
	return {
		...raw,
		roots: Array.isArray(raw.roots) ? raw.roots : [],
		conflicts: Array.isArray(raw.conflicts) ? raw.conflicts : []
	};
}

export async function fetchStorageOverview(signal?: AbortSignal): Promise<StorageOverview> {
	return normalizeOverview(await apiRequest<StorageOverview>('/storage', { signal }));
}

export async function rescanStorage(): Promise<StorageRescanResponse> {
	const raw = await apiRequest<StorageRescanResponse>('/storage/rescan', { method: 'POST' });
	return {
		...raw,
		overview: normalizeOverview(raw.overview),
		added: Array.isArray(raw.added) ? raw.added : [],
		removed: Array.isArray(raw.removed) ? raw.removed : [],
		updated: Array.isArray(raw.updated) ? raw.updated : []
	};
}

export async function listStorageSubfolders(
	path: string,
	signal?: AbortSignal
): Promise<{ path: string; entries: StorageSubfolderEntry[] }> {
	const raw = await apiRequest<{ path: string; entries: StorageSubfolderEntry[] }>(
		`/storage/subfolders?path=${encodeURIComponent(path)}`,
		{ signal }
	);
	return { path: raw.path, entries: Array.isArray(raw.entries) ? raw.entries : [] };
}

export async function diagnoseMissingDrive(input: {
	expectedPath: string;
	hostPath?: string;
	mountName?: string;
	readOnly?: boolean;
}): Promise<MissingDriveDiagnostic> {
	const raw = await apiRequest<MissingDriveDiagnostic>('/storage/diagnose', {
		method: 'POST',
		body: input
	});
	return {
		...raw,
		findings: Array.isArray(raw.findings) ? raw.findings : [],
		nextSteps: Array.isArray(raw.nextSteps) ? raw.nextSteps : []
	};
}

export function addStorageMount(input: {
	name: string;
	path: string;
	readOnly: boolean;
	autoDiscover: boolean;
	kind?: 'drive' | 'place';
}): Promise<{ root: StorageRootInfo | null }> {
	return apiRequest<{ root: StorageRootInfo | null }>('/storage/mounts', {
		method: 'POST',
		body: input
	});
}

export function updateStorageMount(
	name: string,
	input: { readOnly: boolean; autoDiscover: boolean; kind?: 'drive' | 'place' }
): Promise<{ root: StorageRootInfo | null }> {
	return apiRequest<{ root: StorageRootInfo | null }>(
		`/storage/mounts/${encodeURIComponent(name)}`,
		{ method: 'PATCH', body: input }
	);
}

export function removeStorageMount(name: string): Promise<void> {
	return apiRequest<void>(`/storage/mounts/${encodeURIComponent(name)}`, { method: 'DELETE' });
}

export function previewTrashPolicy(
	mountName: string,
	policy: TrashPolicy
): Promise<TrashPolicyPreview> {
	return apiRequest<TrashPolicyPreview>(
		`/storage/mounts/${encodeURIComponent(mountName)}/trash-policy/preview`,
		{ method: 'POST', body: policy }
	);
}

export function updateTrashPolicy(
	mountName: string,
	policy: TrashPolicy
): Promise<{ policy: TrashPolicy }> {
	return apiRequest<{ policy: TrashPolicy }>(
		`/storage/mounts/${encodeURIComponent(mountName)}/trash-policy`,
		{ method: 'PUT', body: policy }
	);
}

export function statusLabel(status: MountStatus): string {
	switch (status) {
		case 'available':
			return 'Available';
		case 'read_only':
			return 'Read only';
		case 'permission_denied':
			return 'Permission denied';
		default:
			return 'Unavailable';
	}
}

export interface StorageDrive {
	device: string;
	mountPoint: string;
	fsType: string;
	readOnly: boolean;
	totalBytes: number;
	freeBytes: number;
}

export async function storageDrives(signal?: AbortSignal): Promise<StorageDrive[]> {
	const data = await apiRequest<unknown>('/storage/drives', { signal });
	return array(data, 'drives').map((item) => {
		const drive = record(item, 'drive');
		const totalBytes = optionalByteCount(drive.totalBytes, 'total bytes');
		const freeBytes = optionalByteCount(drive.freeBytes, 'free bytes');
		if (totalBytes === undefined || freeBytes === undefined || freeBytes > totalBytes)
			throw new Error('Invalid drive capacity');
		return {
			device: nonEmptyString(drive.device, 'device'),
			mountPoint: nonEmptyString(drive.mountPoint, 'mount point'),
			fsType: nonEmptyString(drive.fsType, 'file system'),
			readOnly: boolean(drive.readOnly, 'read only'),
			totalBytes,
			freeBytes
		};
	});
}
