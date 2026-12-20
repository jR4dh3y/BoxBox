// The sample server the preview opens: a few drives with believable homelab
// files. Every instance of the preview gets its own copy to change.

import type { Entry, Folder, TextFile } from './fs';
import { picture } from './pictures';

/** Mounts the preview treats as read-only, like `read_only: true` mounts. */
export const readOnlyMounts: ReadonlySet<string> = new Set(['backups']);

function folder(name: string, children: Entry[] = []): Folder {
  return { kind: 'folder', name, children };
}

function text(name: string, content: string): TextFile {
  return { kind: 'text', name, content };
}

const compose = `services:
  boxbox:
    image: ghcr.io/jr4dh3y/boxbox:v0.4.2
    restart: unless-stopped
    ports:
      - "8080:8080"
    volumes:
      - /srv/media:/media/media
      - boxbox-data:/data

  jellyfin:
    image: jellyfin/jellyfin:latest
    ports:
      - "8096:8096"
    volumes:
      - /srv/media:/media:ro

volumes:
  boxbox-data:
`;

const photos = ['Tide pools', 'West beach', 'Low tide', 'Across the bay', 'Cliff walk', 'Mooring', 'Lighthouse', 'Pasture', 'Valley', 'Back road', 'Lookout', 'Pier', 'Shoreline'];

export function createSampleFs(): Folder {
  return folder('', [
    folder('root', [
      folder('etc', [
        text('fstab', '# <device>  <dir>          <type>  <options>  <dump> <fsck>\n/dev/sda2   /             ext4    defaults   0      1\n/dev/sdc1   /mnt/storage  ntfs-3g defaults   0      0\n'),
        text('hosts', '127.0.0.1   localhost\n192.168.1.20  nas.lan\n192.168.1.21  jellyfin.lan\n')
      ]),
      folder('srv', [folder('media')])
    ]),
    folder('storage', [
      folder('movies', [text('watchlist.md', '# Watchlist\n\n- [ ] Rush (2013)\n- [x] Senna (2010)\n- [ ] Ford v Ferrari (2019)\n')]),
      folder('photos', [picture('River.jpg'), picture('Summit.jpg'), picture('Across the bay.jpg')]),
      folder('stacks', [text('docker-compose.yml', compose)])
    ]),
    folder('archive', [
      folder('2024', [picture('Fog.jpg'), picture('Blossoms.jpg')]),
      folder('2025', [picture('Back road.jpg'), text('index.md', '# 2025\n\nScans and exports, sorted by month.\n')])
    ]),
    folder('backups', [
      text('nightly.log', '02:00:01 snapshot started\n02:03:44 59.67 GB in 18,204 files\n02:03:45 snapshot 7f3a91c saved\n02:03:45 pruned 2 snapshots older than 30 days\n'),
      text('restic.conf', 'repository: rclone:backups_remote:nas\nschedule: daily\nkeep-daily: 30\n')
    ]),
    folder('home', [
      folder('Desktop', [text('todo.txt', 'label the new drives\nrenew the domain\nmove photos off the phone\n')]),
      folder('Downloads', [picture('Hills.jpg'), text('release-notes.md', '# BoxBox v0.4.2\n\nCopy files between local folders and a paired server.\n')]),
      folder('Documents', [
        text('Caddyfile', 'files.example.com {\n\treverse_proxy localhost:8080\n}\n'),
        text('docker-compose.yml', compose),
        text('notes.md', '# Homelab notes\n\n- BoxBox on :8080\n- Jellyfin on :8096\n- Backups run at 02:00\n')
      ]),
      folder('Music', [text('playlist.m3u', '#EXTM3U\nlofi/01-rain.flac\nlofi/02-night-drive.flac\n')]),
      folder('Pictures', [
        folder('Posters', [
          { kind: 'image', name: 'Bloom.jpg', src: '/media/posters/Bloom.jpg', bytes: 29432 },
          { kind: 'image', name: 'Chroma.jpg', src: '/media/posters/Chroma.jpg', bytes: 36949 },
          { kind: 'image', name: 'Current.jpg', src: '/media/posters/Current.jpg', bytes: 60585 },
          { kind: 'image', name: 'Drift.jpg', src: '/media/posters/Drift.jpg', bytes: 40073 },
          { kind: 'image', name: 'Echo.jpg', src: '/media/posters/Echo.jpg', bytes: 39940 },
          { kind: 'image', name: 'Field.jpg', src: '/media/posters/Field.jpg', bytes: 36199 },
          { kind: 'image', name: 'Light.jpg', src: '/media/posters/Light.jpg', bytes: 52246 },
          { kind: 'image', name: 'Orbit.jpg', src: '/media/posters/Orbit.jpg', bytes: 50446 },
          { kind: 'image', name: 'Phase.jpg', src: '/media/posters/Phase.jpg', bytes: 45869 },
          { kind: 'image', name: 'Prism.jpg', src: '/media/posters/Prism.jpg', bytes: 41195 },
          { kind: 'image', name: 'Prismatics.jpg', src: '/media/posters/Prismatics.jpg', bytes: 36087 },
          { kind: 'image', name: 'Pulse.jpg', src: '/media/posters/Pulse.jpg', bytes: 45143 },
          { kind: 'image', name: 'Signal.jpg', src: '/media/posters/Signal.jpg', bytes: 31630 },
          { kind: 'image', name: 'Spiral.jpg', src: '/media/posters/Spiral.jpg', bytes: 37621 },
          { kind: 'image', name: 'Stack.jpg', src: '/media/posters/Stack.jpg', bytes: 51181 },
          { kind: 'image', name: 'Tempo.jpg', src: '/media/posters/Tempo.jpg', bytes: 36772 },
          { kind: 'image', name: 'Tilt.jpg', src: '/media/posters/Tilt.jpg', bytes: 37157 },
          { kind: 'image', name: 'Wave.jpg', src: '/media/posters/Wave.jpg', bytes: 30999 },
        ]),
        folder('2026', [folder('summer-trip', ['Tide pools.jpg', 'Mooring.jpg', 'West beach.jpg', 'Cliff walk.jpg'].map(picture))]),
        ...photos.map((name) => picture(`${name}.jpg`))
      ]),
      folder('Videos')
    ])
  ]);
}
