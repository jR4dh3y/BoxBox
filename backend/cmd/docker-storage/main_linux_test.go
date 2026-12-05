package main

import (
	"math"
	"os"
	"path/filepath"
	"strconv"
	"testing"
)

func TestParseIDBounds(t *testing.T) {
	for _, value := range []string{"", "-1", "0", "abc", "4294967295"} {
		if _, err := parseID("PUID", value); err == nil {
			t.Errorf("parseID(%q) accepted an out-of-range value", value)
		}
	}
	for _, value := range []string{"1", "1000", "2147483647", "3000000000", "4294967294"} {
		want, err := strconv.ParseUint(value, 10, 32)
		if err != nil {
			t.Fatal(err)
		}
		id, err := parseID("PUID", value)
		if err != nil || id != uint32(want) {
			t.Errorf("parseID(%q) = %d, %v; want %d", value, id, err, want)
		}
	}
}

func TestChownIDsAboveInt32(t *testing.T) {
	id, err := parseID("PUID", "3000000000")
	if err != nil {
		t.Fatal(err)
	}
	uid, gid, err := chownIDs(id, 1)
	if strconv.IntSize == 64 {
		if err != nil || uid <= math.MaxInt32 || gid != 1 {
			t.Fatalf("chownIDs on a 64-bit platform = %d, %d, %v", uid, gid, err)
		}
		return
	}
	if err == nil {
		t.Fatalf("chownIDs accepted ID %d on a 32-bit platform", id)
	}
	if _, _, err := chownIDs(1, 1); err != nil {
		t.Fatalf("chownIDs rejected an ordinary ID: %v", err)
	}
}

func TestRepairOwnershipThroughDirectoryLink(t *testing.T) {
	dir := t.TempDir()
	data := filepath.Join(dir, "data")
	if err := os.Mkdir(data, 0o700); err != nil {
		t.Fatal(err)
	}
	link := filepath.Join(dir, "state")
	if err := os.Symlink(data, link); err != nil {
		t.Fatal(err)
	}
	marker := filepath.Join(data, ownerMarker)
	target := filepath.Join(dir, "reference")
	if err := os.WriteFile(target, []byte("reference"), 0o600); err != nil {
		t.Fatal(err)
	}
	if err := os.Symlink(target, marker); err != nil {
		t.Fatal(err)
	}
	uid, gid := uint32(os.Getuid()), uint32(os.Getgid())
	if err := repairOwnership(link, uid, gid, false); err == nil {
		t.Fatal("ownership repair followed a link where a directory was required")
	}
	if err := repairOwnership(link, uid, gid, true); err != nil {
		t.Fatal(err)
	}
	before, err := os.Lstat(marker)
	if err != nil || !before.Mode().IsRegular() {
		t.Fatalf("expected a regular marker file, got %v, %v", before, err)
	}
	contents, err := os.ReadFile(target)
	if err != nil || string(contents) != "reference" {
		t.Fatalf("unexpected reference file content %q, %v", contents, err)
	}
	if err := repairOwnership(link, uid, gid, true); err != nil {
		t.Fatal(err)
	}
	after, err := os.Lstat(marker)
	if err != nil || !os.SameFile(before, after) {
		t.Fatalf("second repair replaced the marker, stat error: %v", err)
	}
}
