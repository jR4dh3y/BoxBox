import { formatFileSize } from './format';

// Kept apart from upload.ts so the page can read upload rows without loading the hashing code.

export type UploadStatus =
	'pending' | 'preparing' | 'uploading' | 'complete' | 'error' | 'cancelled';

export function isActiveUpload(status: UploadStatus): boolean {
	return status === 'pending' || status === 'preparing' || status === 'uploading';
}

interface UploadRowSource {
	status: UploadStatus;
	totalSize: number;
	preparedSize: number;
	uploadedSize: number;
	percentage: number;
	error?: string;
}

export interface UploadRow {
	label: string;
	percent: number;
	detail: string;
}

function percentOf(done: number, total: number): number {
	return total === 0 ? 100 : Math.round((done / total) * 100);
}

/** What one row of the upload panel shows for the current phase. */
export function uploadRow(upload: UploadRowSource): UploadRow {
	const total = formatFileSize(upload.totalSize);
	const sent = `${formatFileSize(upload.uploadedSize)} of ${total}`;
	switch (upload.status) {
		case 'pending':
			return { label: 'Waiting', percent: upload.percentage, detail: sent };
		case 'preparing': {
			const percent = percentOf(upload.preparedSize, upload.totalSize);
			return {
				label: `Preparing upload ${percent}%`,
				percent,
				detail: `${formatFileSize(upload.preparedSize)} of ${total} read`
			};
		}
		case 'uploading':
			return {
				label: `Uploading ${upload.percentage}%`,
				percent: upload.percentage,
				detail: `${sent} sent`
			};
		case 'complete':
			return { label: 'Done', percent: 100, detail: sent };
		case 'error':
			return { label: upload.error || 'Failed', percent: upload.percentage, detail: sent };
		case 'cancelled':
			return { label: 'Cancelled', percent: upload.percentage, detail: sent };
	}
}

/** Panel header: a lone upload names its phase, several are counted. */
export function uploadHeader(uploads: readonly Pick<UploadRowSource, 'status'>[]): string {
	const active = uploads.filter((upload) => isActiveUpload(upload.status));
	const total = uploads.length;
	if (total === 0) return 'Uploads';
	if (active.length === 0) return `${total} upload${total !== 1 ? 's' : ''} complete`;
	if (total === 1)
		return active[0].status === 'preparing' ? 'Preparing upload' : 'Uploading 1 file';
	return `Uploading ${active.length} of ${total}`;
}
