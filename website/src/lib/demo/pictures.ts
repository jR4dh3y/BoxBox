import type { ImageFile } from './fs';

// Local JPEGs. Source links and photographers are in PHOTO-CREDITS.md.
const photos: Record<string, number> = {
  'Tide pools': 82533,
  'West beach': 148344,
  'Low tide': 102072,
  'Across the bay': 93242,
  'Cliff walk': 85675,
  'Mooring': 114208,
  'Lighthouse': 105985,
  'Pasture': 118221,
  'Valley': 73237,
  'Back road': 113411,
  'Lookout': 153325,
  'Pier': 115567,
  'Shoreline': 64321,
  'Headland': 101254,
  'River': 71392,
  'Falls': 153117,
  'Orchard': 162434,
  'Summit': 186227,
  'Hills': 68583,
  'Fog': 57039,
  'Blossoms': 98095,
};

export function picture(name: string): ImageFile {
  const stem = name.replace(/\.jpg$/, '');
  const key = Object.hasOwn(photos, stem) ? stem : 'Headland';
  return { kind: 'image', name, src: `/media/coast/${key}.jpg`, bytes: photos[key] };
}

export function thumbnailUrl(file: ImageFile): string {
  return file.src.startsWith('/media/coast/') ? file.src.replace(/\.jpg$/, '.webp') : file.src;
}
