/**
 * Upload store using Svelte 5 runes
 * Manages sequential file uploads with progress tracking
 */

import type { UploadProgress, UploadOptions } from '#lib/utils/upload.js';
import { isActiveUpload } from '#lib/utils/uploadStatus.js';
import { generateUploadId, getChunkCount } from '#lib/utils/uploadIds.js';
import { uploadChunkSize } from '#lib/utils/uploadConfig.js';
import { CONFIG } from '#lib/config.js';
import type { UploadEntry } from '#lib/utils/uploadEntries.js';
import { uploadQueue } from './uploadQueue.svelte';
import { rememberUse } from '#lib/browse/recentUse.js';
import { browseRequests } from '#lib/browse/requests.svelte.js';

export type { UploadProgress };

/**
 * Upload queue item
 */
interface QueueItem {
	file: File;
	destPath: string;
	uploadId: string;
	/** Name shown in progress: the path below the destination. */
	displayName: string;
	/** The sign-in that queued it, whose Recent list it joins. */
	session: AbortSignal;
}

/**
 * Upload store class using Svelte 5 runes
 * Handles sequential uploads (one at a time)
 */
class UploadStore {
	/** Current uploads with their progress */
	uploads = $state<UploadProgress[]>([]);

	/** Whether an upload is currently in progress */
	isUploading = $state(false);

	/** Queue for pending uploads */
	private queue: QueueItem[] = [];

	/** Active uploads and their cancellation controllers. */
	private controllers = new Map<string, AbortController>();
	private activeWorkers = 0;
	private refreshPending = false;

	/**
	 * Derived: whether there are any uploads (active or completed)
	 */
	get hasUploads(): boolean {
		return this.uploads.length > 0;
	}

	/**
	 * Derived: count of completed/error/cancelled uploads
	 */
	get completedCount(): number {
		return this.uploads.filter(
			(u) => u.status === 'complete' || u.status === 'error' || u.status === 'cancelled'
		).length;
	}

	/**
	 * Add files to the upload queue. Folder uploads keep each file's relative path;
	 * the server creates the missing folders.
	 * @param entries Files with their path below the destination
	 * @param destPath Destination directory path (virtual path like "media/movies")
	 */
	addFiles(entries: UploadEntry[], destPath: string): void {
		const session = browseRequests.sessionSignal;
		for (const { file, relativePath } of entries) {
			const uploadId = generateUploadId();
			const filePath = destPath ? `${destPath}/${relativePath}` : relativePath;

			// Add to queue
			this.queue.push({ file, destPath: filePath, uploadId, displayName: relativePath, session });

			// Add initial progress entry
			const progress: UploadProgress = {
				uploadId,
				fileName: relativePath,
				totalSize: file.size,
				preparedSize: 0,
				uploadedSize: 0,
				percentage: 0,
				currentChunk: 0,
				totalChunks: getChunkCount(file.size, CONFIG.upload.defaultChunkSize),
				status: 'pending'
			};

			this.uploads = [...this.uploads, progress];
		}

		// Start processing queue if not already
		this.processQueue();
	}

	/**
	 * Fill the bounded upload worker pool.
	 */
	private processQueue(): void {
		while (this.activeWorkers < CONFIG.upload.maxConcurrentUploads && this.queue.length > 0) {
			const item = this.queue.shift()!;

			// Check if this upload was cancelled before starting
			const existingProgress = this.uploads.find((u) => u.uploadId === item.uploadId);
			if (existingProgress?.status === 'cancelled') {
				continue;
			}

			this.activeWorkers++;
			this.isUploading = true;
			void this.processItem(item);
		}
	}

	private async processItem(item: QueueItem): Promise<void> {
		const controller = new AbortController();
		this.controllers.set(item.uploadId, controller);

		try {
			const chunkSize = await uploadChunkSize(item.destPath);
			// Cancelled while waiting: leave the cancelled state as it is.
			if (controller.signal.aborted) return;

			const options: UploadOptions = {
				uploadId: item.uploadId,
				chunkSize,
				signal: controller.signal,
				onProgress: (progress) => {
					this.updateProgress(item.uploadId, progress);
				}
			};
			// The transfer and hashing code loads with the first upload, not with the page.
			const { resumeUpload } = await import('#lib/utils/upload.js');
			if (controller.signal.aborted) return;
			const result = await resumeUpload(item.file, item.destPath, item.uploadId, options);

			if (result.success) {
				const totalChunks = getChunkCount(item.file.size, chunkSize);
				this.updateProgress(item.uploadId, {
					uploadId: item.uploadId,
					fileName: item.displayName,
					totalSize: item.file.size,
					preparedSize: item.file.size,
					uploadedSize: item.file.size,
					percentage: 100,
					currentChunk: totalChunks,
					totalChunks,
					status: 'complete'
				});
				this.refreshPending = true;
				// A folder upload should not displace every file opened by hand.
				if (!item.displayName.includes('/')) rememberUse([item.destPath], item.session);
				uploadQueue.onComplete?.(item.displayName, true);
			} else {
				this.markFailed(item, result.error || 'Upload failed');
			}
		} catch (err) {
			this.markFailed(item, err instanceof Error ? err.message : 'Upload failed');
		} finally {
			this.controllers.delete(item.uploadId);
			this.activeWorkers--;
			this.processQueue();
			if (this.activeWorkers === 0 && this.queue.length === 0) {
				this.isUploading = false;
				if (this.refreshPending) {
					this.refreshPending = false;
					uploadQueue.onRefreshNeeded?.();
				}
			}
		}
	}

	private markFailed(item: QueueItem, error: string): void {
		const upload = this.uploads.find((candidate) => candidate.uploadId === item.uploadId);
		if (!upload || upload.status === 'cancelled') {
			return;
		}
		this.updateProgress(item.uploadId, {
			uploadId: item.uploadId,
			fileName: item.displayName,
			totalSize: item.file.size,
			preparedSize: 0,
			uploadedSize: 0,
			percentage: 0,
			currentChunk: 0,
			totalChunks: getChunkCount(item.file.size, CONFIG.upload.defaultChunkSize),
			status: 'error',
			error
		});
		uploadQueue.onComplete?.(item.displayName, false, error);
	}

	/**
	 * Update progress for an upload
	 */
	private updateProgress(uploadId: string, progress: UploadProgress): void {
		// Keep the queued display name (the relative path for folder uploads).
		this.uploads = this.uploads.map((u) =>
			u.uploadId === uploadId ? { ...progress, fileName: u.fileName } : u
		);
	}

	/**
	 * Cancel an upload
	 */
	cancel(uploadId: string): void {
		// If it's the current upload, abort it
		this.controllers.get(uploadId)?.abort();

		// Remove from queue if pending
		this.queue = this.queue.filter((q) => q.uploadId !== uploadId);

		// Update status
		this.uploads = this.uploads.map((u) =>
			u.uploadId === uploadId && isActiveUpload(u.status)
				? { ...u, status: 'cancelled' as const }
				: u
		);
	}

	/**
	 * Remove an upload from the list (only for completed/error/cancelled)
	 */
	remove(uploadId: string): void {
		const upload = this.uploads.find((u) => u.uploadId === uploadId);
		if (
			upload &&
			(upload.status === 'complete' || upload.status === 'error' || upload.status === 'cancelled')
		) {
			this.uploads = this.uploads.filter((u) => u.uploadId !== uploadId);
		}
	}

	/**
	 * Clear all completed/error/cancelled uploads
	 */
	clearFinished(): void {
		this.uploads = this.uploads.filter((u) => isActiveUpload(u.status));
	}

	/**
	 * Clear all uploads and cancel any in progress
	 */
	clearAll(): void {
		// Cancel current upload
		for (const controller of this.controllers.values()) controller.abort();
		this.controllers.clear();

		// Clear queue
		this.queue = [];

		// Clear all uploads
		this.uploads = [];
		this.isUploading = this.activeWorkers > 0;
		this.refreshPending = false;
	}
}

/**
 * Singleton upload store instance
 */
export const uploadStore = new UploadStore();
