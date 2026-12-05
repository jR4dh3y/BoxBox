package main

import (
	"os"
	"path/filepath"
	"testing"
)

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
