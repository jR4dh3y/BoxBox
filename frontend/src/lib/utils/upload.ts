/**
 * Chunked upload utility with progress tracking and resume support
 */

import { sha256 } from '@noble/hashes/sha2.js';
import { bytesToHex } from '@noble/hashes/utils.js';
import { getAccessToken } from '#lib/api/client.js';
import { array, boolean, isRecord, optionalString, record, string } from '#lib/api/parse.js';
import {
	number,
	parseRemotePath,
	pathEndpoint,
	qualifyPath,
	sourceEndpoint
} from '#lib/api/remotePaths.js';
import { CONFIG } from '#lib/config.js';
import { generateUploadId, getChunkCount } from './uploadIds';
import type { UploadStatus } from './uploadStatus';

const DEFAULT_CHUNK_SIZE = CONFIG.upload.defaultChunkSize;

/**
 * Upload progress callback
 */
export type UploadProgressCallback = (progress: UploadProgress) => void;

/**
 * Upload progress information
 */
export interface UploadProgress {
	uploadId: string;
	fileName: string;
	totalSize: number;
	/** Bytes read for the checksum before the first chunk is sent. */
	preparedSize: number;
	uploadedSize: number;
	percentage: number;
	currentChunk: number;
	totalChunks: number;
	status: UploadStatus;
	error?: string;
}

/**
 * Upload options
 */
export interface UploadOptions {
	uploadId?: string;
	chunkSize?: number;
	onProgress?: UploadProgressCallback;
	signal?: AbortSignal;
}

/**
 * Upload response from the server
 */
interface UploadResponse {
	uploadId: string;
	chunkIndex: number;
	receivedChunks: number;
	totalChunks: number;
	complete: boolean;
	path?: string;
}

/**
 * Upload status response from the server
 */
interface UploadStatusResponse {
	uploadId: string;
	path: string;
	totalChunks: number;
	receivedChunks: number;
	missingChunks: number[];
	nextChunk?: number;
	complete: boolean;
	createdAt: string;
	lastActivity: string;
}

function parseUploadResponse(value: unknown, path: string): UploadResponse {
	const response = record(value, 'upload response');
	const resultPath = optionalString(response.path, 'upload path');
	return {
		uploadId: string(response.uploadId, 'upload ID'),
		chunkIndex: number(response.chunkIndex, 'chunk index'),
		receivedChunks: number(response.receivedChunks, 'received chunks'),
		totalChunks: number(response.totalChunks, 'total chunks'),
		complete: boolean(response.complete, 'upload complete'),
		...(resultPath ? { path: qualifyPath(parseRemotePath(path), resultPath) } : {})
	};
}

function parseUploadStatus(value: unknown, path: string, startChunk: number): UploadStatusResponse {
	const response = record(value, 'upload status');
	const totalChunks = number(response.totalChunks, 'total chunks');
	const nextChunk =
		response.nextChunk === undefined ? undefined : number(response.nextChunk, 'next chunk');
	if (
		nextChunk !== undefined &&
		(!Number.isSafeInteger(nextChunk) || nextChunk <= startChunk || nextChunk >= totalChunks)
	) {
		throw new Error('Invalid upload status page');
	}
	return {
		uploadId: string(response.uploadId, 'upload ID'),
		path: qualifyPath(parseRemotePath(path), string(response.path, 'upload path')),
		totalChunks,
		nextChunk,
		receivedChunks: number(response.receivedChunks, 'received chunks'),
		missingChunks: array(response.missingChunks, 'missing chunks').map((chunk) =>
			number(chunk, 'chunk index')
		),
		complete: boolean(response.complete, 'upload complete'),
		createdAt: string(response.createdAt, 'created time'),
		lastActivity: string(response.lastActivity, 'last activity')
	};
}

/**
 * Calculate SHA-256 checksum of a file
 */
export async function calculateChecksum(file: File): Promise<string> {
	return calculateChecksumStreaming(file);
}

/**
 * Calculate SHA-256 checksum of file chunks (for large files)
 */
export async function calculateChecksumStreaming(
	file: File,
	chunkSize: number = DEFAULT_CHUNK_SIZE,
	signal?: AbortSignal,
	onProcessed?: (bytes: number) => void
): Promise<string> {
	const hasher = sha256.create();
	const safeChunkSize = Math.max(1, chunkSize);
	let chunksRead = 0;

	for (let offset = 0; offset < file.size; offset += safeChunkSize) {
		if (signal?.aborted) {
			throw new Error('Upload cancelled');
		}

		const end = Math.min(offset + safeChunkSize, file.size);
		hasher.update(new Uint8Array(await file.slice(offset, end).arrayBuffer()));
		onProcessed?.(end);

		chunksRead++;
		if (chunksRead % 8 === 0) {
			await new Promise((resolve) => setTimeout(resolve, 0));
		}
	}

	return bytesToHex(hasher.digest());
}

/**
 * Split a file into chunks
 */
export function* splitFileIntoChunks(
	file: File,
	chunkSize: number = DEFAULT_CHUNK_SIZE
): Generator<{ index: number; blob: Blob; isLast: boolean }> {
	const totalChunks = getChunkCount(file.size, chunkSize);

	for (let i = 0; i < totalChunks; i++) {
		const start = i * chunkSize;
		const end = Math.min(start + chunkSize, file.size);
		const blob = file.slice(start, end);

		yield {
			index: i,
			blob,
			isLast: i === totalChunks - 1
		};
	}
}

function calculateUploadedSize(
	uploadedChunks: number,
	fileSize: number,
	chunkSize: number
): number {
	return Math.min(uploadedChunks * chunkSize, fileSize);
}

/** Hashes the file while reporting bytes read, then hands the row to the sending phase. */
async function prepareUpload(
	file: File,
	chunkSize: number,
	signal: AbortSignal | undefined,
	progress: UploadProgress,
	reportProgress: () => void
): Promise<string> {
	progress.status = 'preparing';
	progress.preparedSize = 0;
	reportProgress();
	const checksum = await calculateChecksumStreaming(file, chunkSize, signal, (bytes) => {
		progress.preparedSize = bytes;
		reportProgress();
	});
	progress.preparedSize = file.size;
	return checksum;
}

/**
 * Upload a single chunk
 */
async function uploadChunk(
	path: string,
	uploadId: string,
	chunkIndex: number,
	totalChunks: number,
	chunkSize: number,
	totalSize: number,
	chunkData: Blob,
	checksum?: string,
	signal?: AbortSignal,
	onUploadProgress?: (loaded: number) => void
): Promise<UploadResponse> {
	const headers: Record<string, string> = {
		'X-Upload-ID': uploadId,
		'X-Chunk-Index': chunkIndex.toString(),
		'X-Total-Chunks': totalChunks.toString(),
		'X-Chunk-Size': chunkSize.toString(),
		'X-Total-Size': totalSize.toString(),
		'Content-Type': 'application/octet-stream'
	};

	// Add checksum on final chunk
	if (checksum) {
		headers['X-Checksum'] = `sha256:${checksum}`;
	}

	// Add auth token
	const token = getAccessToken();
	if (token) {
		headers['Authorization'] = `Bearer ${token}`;
	}

	return new Promise((resolve, reject) => {
		const xhr = new XMLHttpRequest();
		const abortHandler = () => {
			xhr.abort();
			reject(new Error('Upload cancelled'));
		};

		xhr.open('POST', `/api/v1${pathEndpoint(path, '/stream/upload')}`);

		for (const [key, value] of Object.entries(headers)) {
			xhr.setRequestHeader(key, value);
		}

		xhr.upload.onprogress = (event) => {
			if (event.lengthComputable) {
				onUploadProgress?.(event.loaded);
			}
		};

		xhr.onload = () => {
			signal?.removeEventListener('abort', abortHandler);

			if (xhr.status < 200 || xhr.status >= 300) {
				let message = `Upload failed with status ${xhr.status}`;
				try {
					const errorData: unknown = JSON.parse(xhr.responseText);
					if (isRecord(errorData) && typeof errorData.error === 'string') message = errorData.error;
				} catch {
					// Keep the HTTP status message when the server response is not JSON.
				}
				reject(new Error(message));
				return;
			}

			try {
				resolve(parseUploadResponse(JSON.parse(xhr.responseText), path));
			} catch {
				reject(new Error('Invalid upload response'));
			}
		};

		xhr.onerror = () => {
			signal?.removeEventListener('abort', abortHandler);
			reject(new Error('Upload failed'));
		};
		xhr.onabort = () => {
			signal?.removeEventListener('abort', abortHandler);
			reject(new Error('Upload cancelled'));
		};

		if (signal?.aborted) {
			abortHandler();
			return;
		}

		signal?.addEventListener('abort', abortHandler, { once: true });
		xhr.send(chunkData);
	});
}

/**
 * Get upload status for resuming
 */
export async function getUploadStatus(
	uploadId: string,
	destinationPath = '',
	startChunk = 0
): Promise<UploadStatusResponse | null> {
	const token = getAccessToken();
	const headers: Record<string, string> = {};

	if (token) {
		headers['Authorization'] = `Bearer ${token}`;
	}

	try {
		const query = new URLSearchParams({ uploadId });
		if (startChunk) query.set('startChunk', String(startChunk));
		const response = await fetch(
			`/api/v1${sourceEndpoint(parseRemotePath(destinationPath), '/stream/upload/status/')}?${query}`,
			{
				method: 'GET',
				headers
			}
		);

		if (response.status === 404) {
			return null;
		}

		if (!response.ok) {
			throw new Error('Failed to get upload status');
		}

		return parseUploadStatus(await response.json(), destinationPath, startChunk);
	} catch {
		return null;
	}
}

/**
 * Upload a file with chunking, progress tracking, and resume support
 */
export async function uploadFile(
	file: File,
	destinationPath: string,
	options: UploadOptions = {}
): Promise<{ success: boolean; path?: string; error?: string }> {
	const {
		uploadId = generateUploadId(),
		chunkSize = DEFAULT_CHUNK_SIZE,
		onProgress,
		signal
	} = options;

	const totalChunks = getChunkCount(file.size, chunkSize);

	// Initialize progress
	const progress: UploadProgress = {
		uploadId,
		fileName: file.name,
		totalSize: file.size,
		preparedSize: 0,
		uploadedSize: 0,
		percentage: 0,
		currentChunk: 0,
		totalChunks,
		status: 'pending'
	};

	const reportProgress = () => {
		if (onProgress) {
			onProgress({ ...progress });
		}
	};

	try {
		const checksum = await prepareUpload(file, chunkSize, signal, progress, reportProgress);

		// Upload chunks
		for (const chunk of splitFileIntoChunks(file, chunkSize)) {
			// Check for cancellation
			if (signal?.aborted) {
				progress.status = 'cancelled';
				reportProgress();
				return { success: false, error: 'Upload cancelled' };
			}

			progress.status = 'uploading';
			progress.currentChunk = chunk.index;
			reportProgress();

			const response = await uploadChunk(
				destinationPath,
				uploadId,
				chunk.index,
				totalChunks,
				chunkSize,
				file.size,
				chunk.blob,
				chunk.isLast ? checksum : undefined,
				signal,
				(loaded) => {
					progress.uploadedSize = Math.min(chunk.index * chunkSize + loaded, file.size);
					progress.percentage =
						file.size === 0 ? 100 : Math.round((progress.uploadedSize / file.size) * 100);
					reportProgress();
				}
			);

			// Update progress
			progress.uploadedSize = (chunk.index + 1) * chunkSize;
			if (progress.uploadedSize > file.size) {
				progress.uploadedSize = file.size;
			}
			progress.percentage =
				file.size === 0 ? 100 : Math.round((progress.uploadedSize / file.size) * 100);
			reportProgress();

			if (response.complete) {
				progress.status = 'complete';
				progress.percentage = 100;
				progress.uploadedSize = file.size;
				reportProgress();
				return { success: true, path: response.path };
			}
		}

		throw new Error('The server did not confirm upload completion');
	} catch (error) {
		progress.status = 'error';
		progress.error = error instanceof Error ? error.message : 'Upload failed';
		reportProgress();
		return { success: false, error: progress.error };
	}
}

/**
 * Resume an interrupted upload
 */
export async function resumeUpload(
	file: File,
	destinationPath: string,
	uploadId: string,
	options: UploadOptions = {}
): Promise<{ success: boolean; path?: string; error?: string }> {
	const { chunkSize = DEFAULT_CHUNK_SIZE, onProgress, signal } = options;

	// Get current upload status
	const status = await getUploadStatus(uploadId, destinationPath);

	if (!status) {
		// Session expired or not found, start fresh
		return uploadFile(file, destinationPath, { ...options, uploadId });
	}

	if (status.complete) {
		return { success: true, path: status.path };
	}

	const totalChunks = getChunkCount(file.size, chunkSize);
	let missingChunks = new Set(status.missingChunks);
	let nextChunk = status.nextChunk;
	let uploadedChunks = status.receivedChunks;

	// Initialize progress
	const uploadedSize = calculateUploadedSize(status.receivedChunks, file.size, chunkSize);
	const progress: UploadProgress = {
		uploadId,
		fileName: file.name,
		totalSize: file.size,
		preparedSize: 0,
		uploadedSize,
		percentage: file.size === 0 ? 0 : Math.round((uploadedSize / file.size) * 100),
		currentChunk: status.receivedChunks,
		totalChunks,
		status: 'pending'
	};

	const reportProgress = () => {
		if (onProgress) {
			onProgress({ ...progress });
		}
	};

	try {
		const checksum = await prepareUpload(file, chunkSize, signal, progress, reportProgress);

		// Upload only missing chunks
		for (const chunk of splitFileIntoChunks(file, chunkSize)) {
			if (chunk.index === nextChunk) {
				const page = await getUploadStatus(uploadId, destinationPath, nextChunk);
				if (!page || page.totalChunks !== totalChunks || page.uploadId !== uploadId) {
					throw new Error('Could not resume upload');
				}
				missingChunks = new Set(page.missingChunks);
				nextChunk = page.nextChunk;
				uploadedChunks = page.receivedChunks;
			}
			// Skip already uploaded chunks
			if (!missingChunks.has(chunk.index)) {
				continue;
			}

			// Check for cancellation
			if (signal?.aborted) {
				progress.status = 'cancelled';
				reportProgress();
				return { success: false, error: 'Upload cancelled' };
			}

			progress.status = 'uploading';
			progress.currentChunk = chunk.index;
			reportProgress();

			const response = await uploadChunk(
				destinationPath,
				uploadId,
				chunk.index,
				totalChunks,
				chunkSize,
				file.size,
				chunk.blob,
				chunk.isLast ? checksum : undefined,
				signal,
				(loaded) => {
					const baseUploadedSize = calculateUploadedSize(uploadedChunks, file.size, chunkSize);
					progress.uploadedSize = Math.min(baseUploadedSize + loaded, file.size);
					progress.percentage =
						file.size === 0 ? 100 : Math.round((progress.uploadedSize / file.size) * 100);
					reportProgress();
				}
			);

			// Update progress
			uploadedChunks = response.receivedChunks;
			progress.uploadedSize = calculateUploadedSize(uploadedChunks, file.size, chunkSize);
			progress.percentage =
				file.size === 0 ? 100 : Math.round((progress.uploadedSize / file.size) * 100);
			reportProgress();

			if (response.complete) {
				progress.status = 'complete';
				progress.percentage = 100;
				progress.uploadedSize = file.size;
				reportProgress();
				return { success: true, path: response.path };
			}
		}

		throw new Error('The server did not confirm upload completion');
	} catch (error) {
		progress.status = 'error';
		progress.error = error instanceof Error ? error.message : 'Upload failed';
		reportProgress();
		return { success: false, error: progress.error };
	}
}
