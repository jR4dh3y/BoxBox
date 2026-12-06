//go:build linux && (amd64 || arm64 || loong64 || mips64 || mips64le || ppc64 || ppc64le || riscv64 || s390x)
// +build linux
// +build amd64 arm64 loong64 mips64 mips64le ppc64 ppc64le riscv64 s390x

package main

// chownIDs narrows Linux's 32-bit ID space to int. These architectures have a
// 64-bit int, so every valid ID fits.
func chownIDs(uid, gid uint32) (int, int, error) {
	return int(uid), int(gid), nil
}
