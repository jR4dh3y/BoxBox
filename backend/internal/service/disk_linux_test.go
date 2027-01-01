package service

import (
	"strings"
	"testing"
)

func TestParseHostMounts(t *testing.T) {
	table := strings.Join([]string{
		`22 1 8:2 / / rw,relatime shared:1 - ext4 /dev/sda2 rw`,
		`40 22 0:45 /@home /home rw,relatime shared:2 - btrfs /dev/sdb1 rw,subvol=/@home`,
		`41 22 8:2 /srv/my\040files /mnt/my\040files rw - ext4 /dev/sda2 rw`,
		"42 22 8:2 /data\u00a0archive /shared/nested rw - ext4 /dev/sda2 rw",
		`malformed line`,
	}, "\n")
	mounts, err := parseHostMounts(strings.NewReader(table))
	if err != nil {
		t.Fatal(err)
	}
	want := []hostMount{
		{source: "/dev/sda2", fstype: "ext4", id: "22", parent: "1", path: "/", device: "8:2", root: "/"},
		{source: "/dev/sdb1", fstype: "btrfs", id: "40", parent: "22", path: "/home", device: "0:45", root: "/@home", subvolume: "/@home"},
		{source: "/dev/sda2", fstype: "ext4", id: "41", parent: "22", path: "/mnt/my files", device: "8:2", root: "/srv/my files"},
		{source: "/dev/sda2", fstype: "ext4", id: "42", parent: "22", path: "/shared/nested", device: "8:2", root: "/data\u00a0archive"},
	}
	if len(mounts) != len(want) {
		t.Fatalf("parseHostMounts() = %+v, want %+v", mounts, want)
	}
	for i := range want {
		if mounts[i] != want[i] {
			t.Errorf("mount %d = %+v, want %+v", i, mounts[i], want[i])
		}
	}
}

func TestMountedPartitions(t *testing.T) {
	mounts, err := parseHostMounts(strings.NewReader(`1 0 8:1 / / rw - ext4 /dev/root rw
2 1 8:1 /home/alex /home/user rw - ext4 /dev/sda1 rw
3 1 8:2 /Media/Photos /media/Photos rw - ext4 /dev/sda2 rw
4 1 8:3 / /srv/My\040Disk ro,relatime - xfs /dev/sda3 ro
5 1 8:3 / /mnt/alias rw - xfs /dev/sda3 rw
6 1 0:1 / /mnt/nas rw - nfs nas:/data rw
7 1 0:2 / /mnt/tmp rw - tmpfs tmpfs rw
8 1 7:1 / /mnt/iso rw - ext4 /dev/loop1 rw
9 1 8:4 / /boot/efi rw - vfat /dev/sda4 rw
10 1 8:5 / /media/Work rw - ext4 /dev/sda5 rw`))
	if err != nil {
		t.Fatal(err)
	}
	got := mountedPartitions(mounts)
	if len(got) != 3 || got[0].path != "/" || got[1].path != "/srv/My Disk" || !got[1].readOnly || got[2].source != "/dev/sda5" {
		t.Fatalf("mounted partitions: %+v", got)
	}
}

func TestMountedBtrfsSubvolumes(t *testing.T) {
	mounts, err := parseHostMounts(strings.NewReader(`1 0 0:41 /@ / rw - btrfs /dev/sda2 rw,subvolid=256,subvol=/@
2 1 0:42 /@home /home rw - btrfs /dev/sda2 rw,subvolid=257,subvol=/@home
3 1 0:43 /@data/photos /photos rw - btrfs /dev/sdb1 rw,subvol=/@data
4 1 0:44 /my\040data /archive rw - btrfs /dev/sdc1 rw,subvol=/my\040data`))
	if err != nil {
		t.Fatal(err)
	}
	got := mountedPartitions(mounts)
	if len(got) != 2 || got[0].path != "/" || got[1].path != "/archive" {
		t.Fatalf("mounted partitions: %+v", got)
	}
}
