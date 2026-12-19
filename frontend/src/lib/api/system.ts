/**
 * System API module for system-level information
 */

import { api } from './client';
import { nonEmptyString, record } from './parse';
import { parseRemotePath, sourceEndpoint } from './remotePaths';

/** The build of the server that served this app. */
export interface ServerInfo {
	/** `git describe --tags --dirty` output, or `dev` for an unstamped build. */
	version: string;
}

export function parseServerInfo(value: unknown): ServerInfo {
	return { version: nonEmptyString(record(value, 'server info').version, 'server version') };
}

/**
 * Get the local server's build
 * GET /api/v1/system/info
 */
export async function fetchServerInfo(): Promise<ServerInfo> {
	return parseServerInfo(await api.get<unknown>('/system/info'));
}

/**
 * System drive information (from df command)
 */
export interface SystemDrive {
	device: string;
	mountPoint: string;
	fsType?: string;
	totalBytes: number;
	usedBytes: number;
	freeBytes: number;
	usedPct: number;
}

/**
 * System drives response
 */
export interface SystemDrivesResponse {
	drives: SystemDrive[];
}

/** Upload settings chosen by the server operator */
export interface UploadConfig {
	chunkSizeBytes: number;
}

/**
 * Get the chunk size uploads should use
 * GET /api/v1/system/upload
 */
export async function getUploadConfig(destinationPath = ''): Promise<UploadConfig> {
	return api.get<UploadConfig>(sourceEndpoint(parseRemotePath(destinationPath), '/system/upload'));
}

/**
 * Get all system drives/filesystems
 * GET /api/v1/system/drives
 */
export async function getSystemDrives(): Promise<SystemDrivesResponse> {
	return api.get<SystemDrivesResponse>('/system/drives');
}
