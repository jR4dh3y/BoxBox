Vendored from [xattr 0.2.3 on crates.io](https://crates.io/crates/xattr/0.2.3).
Upstream archive SHA-256: `6d1526bbe5aaeb5eb06885f4d987bcdfa5e23187055de9b83fe00156a821fabc`.

Only the Linux and Android missing-attribute errno in `src/sys/mod.rs` is changed.
Remove the patch when GPUI no longer pulls the old xattr through zed-async-tar.
