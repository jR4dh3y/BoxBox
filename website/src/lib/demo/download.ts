import type { FileEntry } from './fs';

function save(blob: Blob, name: string): void {
  const url = URL.createObjectURL(blob);
  const link = document.createElement('a');
  link.href = url;
  link.download = name;
  link.click();
  URL.revokeObjectURL(url);
}

export function downloadFile(file: FileEntry): void {
  if (file.kind === 'text') {
    save(new Blob([file.content], { type: 'text/plain' }), file.name);
    return;
  }
  const link = document.createElement('a');
  link.href = file.src;
  link.download = file.name;
  link.click();
}
