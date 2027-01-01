package model

// ProfileArt is private to the signed-in account and separate from public avatar presets.
type ProfileArt struct {
	Photo string       `json:"photo"`
	Cover ProfileCover `json:"cover"`
}

// A cover is either the default illustration, a photo, or an editable emoji pattern.
type ProfileCover struct {
	Kind   string   `json:"kind"`
	Image  string   `json:"image,omitempty"`
	Emoji  []string `json:"emoji,omitempty"`
	Layout string   `json:"layout,omitempty"`
	Color  string   `json:"color,omitempty"`
	Size   int      `json:"size,omitempty"`
}
