import { readFileAsDataUrl } from '#lib/utils/wallpaper.js';
import { wallpaperFileProblem } from './wallpaperFile.js';

export const photoTypes = 'image/jpeg,image/png,image/webp,image/avif,image/gif';

// Crop before upload so the server receives only the displayed area, without EXIF data.
export async function preparePhoto(file: File, target: 'photo' | 'cover'): Promise<string> {
	if (
		file.type
			? !photoTypes.split(',').includes(file.type)
			: !/\.(jpe?g|png|webp|avif|gif)$/i.test(file.name)
	)
		throw new Error('Choose a JPEG, PNG, WebP, AVIF or GIF photo.');
	const problem = wallpaperFileProblem(file);
	if (problem) throw new Error(problem);
	const bitmap = await createImageBitmap(file).catch(() => {
		throw new Error('Could not open this photo. Try another image.');
	});
	try {
		const canvas = document.createElement('canvas');
		const aspect = target === 'photo' ? 1 : 3.5;
		const width = Math.min(bitmap.width, bitmap.height * aspect);
		const height = width / aspect;
		canvas.width = Math.max(1, Math.round(Math.min(width, target === 'photo' ? 320 : 1440)));
		canvas.height = Math.max(1, Math.round(canvas.width / aspect));
		const context = canvas.getContext('2d');
		if (!context) throw new Error('Photo editing is unavailable in this browser.');
		context.fillStyle = '#252525';
		context.fillRect(0, 0, canvas.width, canvas.height);
		context.imageSmoothingQuality = 'high';
		context.drawImage(
			bitmap,
			(bitmap.width - width) / 2,
			(bitmap.height - height) / 2,
			width,
			height,
			0,
			0,
			canvas.width,
			canvas.height
		);
		const blob = await new Promise<Blob>((resolve, reject) => {
			canvas.toBlob(
				(data) => (data ? resolve(data) : reject(new Error('Could not prepare this photo.'))),
				'image/jpeg',
				0.86
			);
		});
		return readFileAsDataUrl(blob);
	} finally {
		bitmap.close();
	}
}
