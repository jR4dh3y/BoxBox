//go:build linux

package filesystem

import (
	"strings"
	"testing"
)

const mountinfo = `22 1 0:21 / / rw,relatime shared:1 - btrfs /dev/nvme0n1p2 rw,subvol=/@
41 22 0:38 / /srv/media rw,relatime shared:20 - fuse.mergerfs media rw,user_id=0
42 22 0:39 / /srv/cloud\040drive rw,nosuid shared:21 - fuse.rclone gdrive: rw,user_id=1000
43 22 0:40 / /srv/nas rw,relatime shared:22 - nfs4 nas:/export rw,vers=4.2
44 43 0:41 / /srv/nas rw,relatime shared:23 - cifs //nas/share rw
`

func TestMountTypeFindsTheTopmostLongestMount(t *testing.T) {
	cases := map[string]string{
		"/home/mira/Pictures":       "btrfs",
		"/srv/media/Movies":         "fuse.mergerfs",
		"/srv/cloud drive/Photos":   "fuse.rclone",
		"/srv/cloud":                "btrfs",
		"/srv/nas/Documents":        "cifs",
		"/srv/nas":                  "cifs",
		"/srv/mediaextra/elsewhere": "btrfs",
	}
	for path, want := range cases {
		if got := mountType(strings.NewReader(mountinfo), path); got != want {
			t.Errorf("%s: %q, want %q", path, got, want)
		}
	}
	if got := MountType(t.TempDir()); got == "" {
		t.Error("this machine's own mounts were not read")
	}
}
