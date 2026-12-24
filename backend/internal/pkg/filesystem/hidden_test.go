package filesystem

import (
	"errors"
	"os"
	"testing"

	"github.com/spf13/afero"
)

// Model a platform where OpenFile follows a swapped link after Lstat.
type swappedHiddenList struct{ FS }

func (s swappedHiddenList) OpenFile(_ string, _ int, _ os.FileMode) (afero.File, error) {
	return s.Open("/other")
}

func TestHiddenListRejectsDifferentOpenedFile(t *testing.T) {
	fsys := NewMemMapFS()
	for _, path := range []string{"/.hidden", "/other"} {
		if err := fsys.WriteFile(path, []byte("name\n"), 0644); err != nil {
			t.Fatal(err)
		}
	}
	if _, err := ReadHiddenList(swappedHiddenList{fsys}, "/"); !errors.Is(err, ErrHiddenListUnusable) {
		t.Fatalf("swapped list: %v", err)
	}
}
