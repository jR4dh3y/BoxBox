//! Loads only the Vulkan driver(s) for GPUs actually present on this Linux machine.
//!
//! On Wayland, GPUI picks the compositor's GPU from `linux-dmabuf` feedback,
//! but the Vulkan loader still starts every installed driver to list them.
//! Starting NVIDIA's took 58 ms of a 134 ms launch on a laptop drawing with its
//! AMD GPU, and can wake a sleeping discrete GPU. This asks the compositor for
//! its GPU first and has the loader start only that one's driver.
//!
//! On X11 or Wayland compositors without `linux-dmabuf` feedback, scanning
//! `/sys/class/drm/renderD*` avoids loading drivers for hardware that is not
//! installed (or loading hardware ICDs at all on software-only VMs). Any
//! unrecognized DRM render driver disables filtering so fallbacks stay intact.

use anyhow::{bail, Context as _, Result};
use wayland_client::globals::{registry_queue_init, GlobalListContents};
use wayland_client::protocol::wl_registry::WlRegistry;
use wayland_client::{delegate_noop, Connection, Dispatch, Proxy, QueueHandle};
use wayland_protocols::wp::linux_dmabuf::zv1::client::zwp_linux_dmabuf_feedback_v1::{self, ZwpLinuxDmabufFeedbackV1};
use wayland_protocols::wp::linux_dmabuf::zv1::client::zwp_linux_dmabuf_v1::ZwpLinuxDmabufV1;

/// GPUI's variable for the PCI device ID to draw with, which the user may set.
const OVERRIDE: &str = "GPUI_DEVICE_ID";
/// Feedback, and with it the main device, came with version 4.
const FEEDBACK_VERSION: u32 = 4;

#[derive(Default)]
struct State {
    main_device: Option<u64>,
    done: bool,
}

impl Dispatch<WlRegistry, GlobalListContents> for State {
    fn event(_: &mut Self, _: &WlRegistry, _: <WlRegistry as Proxy>::Event, _: &GlobalListContents, _: &Connection, _: &QueueHandle<Self>) {}
}

impl Dispatch<ZwpLinuxDmabufFeedbackV1, ()> for State {
    fn event(state: &mut Self, _: &ZwpLinuxDmabufFeedbackV1, event: zwp_linux_dmabuf_feedback_v1::Event, _: &(), _: &Connection, _: &QueueHandle<Self>) {
        match event {
            // A `dev_t` in the machine's byte order.
            zwp_linux_dmabuf_feedback_v1::Event::MainDevice { device } => {
                state.main_device = device.as_slice().try_into().ok().map(u64::from_ne_bytes);
            }
            zwp_linux_dmabuf_feedback_v1::Event::Done => state.done = true,
            _ => {}
        }
    }
}

delegate_noop!(State: ignore ZwpLinuxDmabufV1);

/// The device number of the compositor's GPU, or None when it does not say.
fn compositor_device() -> Result<Option<u64>> {
    let connection = Connection::connect_to_env().context("cannot reach the compositor")?;
    let (globals, mut queue) = registry_queue_init::<State>(&connection)?;
    let handle = queue.handle();
    let Ok(dmabuf) = globals.bind::<ZwpLinuxDmabufV1, _, _>(&handle, FEEDBACK_VERSION..=FEEDBACK_VERSION, ()) else {
        return Ok(None);
    };
    dmabuf.get_default_feedback(&handle, ());
    let mut state = State::default();
    // The compositor answers at once; a second round covers one that splits its reply.
    for _ in 0..2 {
        queue.roundtrip(&mut state)?;
        if state.done {
            break;
        }
    }
    Ok(state.main_device)
}

/// The sysfs directory of a DRM device's hardware.
fn sysfs_device(device: u64) -> std::path::PathBuf {
    let (major, minor) = (libc::major(device), libc::minor(device));
    format!("/sys/dev/char/{major}:{minor}/device").into()
}

/// The PCI device ID of a DRM device, as sysfs gives it: `0x1638`.
fn pci_device_id(sysfs: &std::path::Path) -> Result<u32> {
    let path = sysfs.join("device");
    let text = std::fs::read_to_string(&path).with_context(|| format!("cannot read {}", path.display()))?;
    parse_id(&text).with_context(|| format!("{} holds no device ID", path.display()))
}

/// Variables through which a user already chose Vulkan drivers.
const DRIVER_CHOICES: [&str; 4] = ["VK_DRIVER_FILES", "VK_ICD_FILENAMES", "VK_LOADER_DRIVERS_SELECT", "VK_LOADER_DRIVERS_DISABLE"];
/// Where the loader finds driver manifests on Linux, below each data and config directory.
const MANIFEST_DIRECTORY: &str = "vulkan/icd.d";

/// Manifest name fragments of the Vulkan drivers for a kernel GPU driver.
fn vulkan_drivers(kernel_driver: &str) -> &'static [&'static str] {
    match kernel_driver {
        // RADV ships radeon_icd.json; AMDVLK, amd_icd64.json.
        "amdgpu" | "radeon" => &["radeon", "amd"],
        "i915" | "xe" => &["intel"],
        "nvidia" => &["nvidia"],
        "nouveau" => &["nouveau"],
        "virtio-pci" | "virtio_gpu" => &["virtio"],
        "asahi" => &["asahi"],
        _ => &[],
    }
}

/// The installed driver manifests, from the loader's search path.
fn installed_manifests() -> Vec<std::path::PathBuf> {
    let data = std::env::var("XDG_DATA_DIRS").ok().filter(|dirs| !dirs.is_empty()).unwrap_or_else(|| "/usr/local/share:/usr/share".into());
    let config = std::env::var("XDG_CONFIG_DIRS").ok().filter(|dirs| !dirs.is_empty()).unwrap_or_else(|| "/etc/xdg".into());
    let home = std::env::var_os("HOME").map(|home| std::path::Path::new(&home).join(".local/share"));
    data.split(':')
        .chain(config.split(':'))
        .map(std::path::PathBuf::from)
        .chain(["/etc".into()])
        .chain(home)
        .filter_map(|directory| std::fs::read_dir(directory.join(MANIFEST_DIRECTORY)).ok())
        .flatten()
        .filter_map(|entry| Some(entry.ok()?.path()))
        .collect()
}

fn manifest_name(manifest: &std::path::Path) -> &str {
    manifest.file_name().and_then(|name| name.to_str()).unwrap_or_default()
}

fn is_driver_of(manifest: &std::path::Path, fragments: &[&str]) -> bool {
    fragments.iter().any(|fragment| manifest_name(manifest).contains(fragment))
}

/// The `VK_LOADER_DRIVERS_SELECT` globs for the drawing GPU, when one of its
/// drivers is installed. Without a match nothing is filtered, or GPUI would have
/// no driver at all.
fn driver_select(kernel_driver: &str, manifests: &[std::path::PathBuf]) -> Option<String> {
    let fragments = vulkan_drivers(kernel_driver);
    let installed = manifests.iter().any(|manifest| is_driver_of(manifest, fragments));
    installed.then(|| fragments.iter().map(|fragment| format!("*{fragment}*")).collect::<Vec<_>>().join(","))
}

/// The `VK_LOADER_DRIVERS_SELECT` globs for the kernel GPU drivers present on
/// this machine, when no compositor GPU hint is available (e.g. X11 or headless).
///
/// - When no DRM render nodes (and no NVIDIA driver) exist, selects `lvp` if
///   installed so software-only machines skip probing absent hardware ICDs.
/// - When hardware DRM render drivers are present, selects those drivers plus
///   `lvp` (when installed) so absent hardware ICDs are skipped while software
///   Vulkan fallback stays available without mutating process env vars later.
/// - When any present hardware DRM render driver is unrecognized or has no
///   installed manifest, returns `None` so the loader keeps its default search.
fn system_driver_select(present_drivers: &[String], manifests: &[std::path::PathBuf]) -> Option<String> {
    let has_lvp = manifests.iter().any(|manifest| is_driver_of(manifest, &["lvp"]));
    if present_drivers.is_empty() {
        return has_lvp.then(|| "*lvp*".to_string());
    }
    let mut globs = Vec::new();
    for driver in present_drivers {
        let fragments = vulkan_drivers(driver);
        if fragments.is_empty() {
            return None;
        }
        let mut matched_driver = false;
        for fragment in fragments {
            if manifests.iter().any(|manifest| is_driver_of(manifest, &[fragment])) {
                matched_driver = true;
                let glob = format!("*{fragment}*");
                if !globs.contains(&glob) {
                    globs.push(glob);
                }
            }
        }
        if !matched_driver {
            return None;
        }
    }
    if has_lvp {
        globs.push("*lvp*".to_string());
    }
    (!globs.is_empty()).then(|| globs.join(","))
}

/// Kernel GPU driver names for every `/sys/class/drm/renderD*` node (plus
/// proprietary NVIDIA when `/dev/nvidiactl` or `/sys/module/nvidia` is present).
fn present_drm_drivers() -> Vec<String> {
    let mut drivers = Vec::new();
    if let Ok(entries) = std::fs::read_dir("/sys/class/drm") {
        for entry in entries.flatten() {
            let name = entry.file_name();
            let Some(name) = name.to_str() else { continue };
            if !name.starts_with("renderD") {
                continue;
            }
            if let Some(driver) = std::fs::read_link(entry.path().join("device/driver"))
                .ok()
                .and_then(|link| Some(link.file_name()?.to_str()?.to_string()))
            {
                if !drivers.contains(&driver) {
                    drivers.push(driver);
                }
            }
        }
    }
    if (std::path::Path::new("/dev/nvidiactl").exists()
        || std::path::Path::new("/sys/module/nvidia").exists())
        && !drivers.iter().any(|driver| driver == "nvidia")
    {
        drivers.push("nvidia".to_string());
    }
    drivers
}

fn matching_manifest_files(manifests: &[std::path::PathBuf], fragments: &[&str]) -> Option<std::ffi::OsString> {
    let mut joined = std::ffi::OsString::new();
    for manifest in manifests {
        if !is_driver_of(manifest, fragments) {
            continue;
        }
        if !joined.is_empty() {
            joined.push(":");
        }
        joined.push(manifest.as_os_str());
    }
    (!joined.is_empty()).then_some(joined)
}

fn apply_driver_filter(manifests: &[std::path::PathBuf], fragments: &[&str], select: &str) {
    if let Some(files) = matching_manifest_files(manifests, fragments) {
        std::env::set_var("VK_DRIVER_FILES", files);
    }
    std::env::set_var("VK_LOADER_DRIVERS_SELECT", select);
}

fn load_only_drivers_for(sysfs: &std::path::Path) -> bool {
    if DRIVER_CHOICES.iter().any(|name| std::env::var_os(name).is_some()) {
        return true;
    }
    let Some(kernel_driver) = std::fs::read_link(sysfs.join("driver")).ok().and_then(|link| Some(link.file_name()?.to_str()?.to_string())) else {
        return false;
    };
    let manifests = installed_manifests();
    let Some(select) = driver_select(&kernel_driver, &manifests) else { return false };
    log::info!("Loading only the {kernel_driver} Vulkan drivers ({select})");
    apply_driver_filter(&manifests, vulkan_drivers(&kernel_driver), &select);
    true
}

fn load_only_present_drivers() {
    if DRIVER_CHOICES.iter().any(|name| std::env::var_os(name).is_some()) {
        return;
    }
    let present = present_drm_drivers();
    let manifests = installed_manifests();
    let Some(select) = system_driver_select(&present, &manifests) else { return };
    log::info!("Loading only present Linux Vulkan drivers ({select})");
    let mut fragments: Vec<&str> = present
        .iter()
        .flat_map(|driver| vulkan_drivers(driver).iter().copied())
        .collect();
    if manifests.iter().any(|manifest| is_driver_of(manifest, &["lvp"])) {
        fragments.push("lvp");
    }
    apply_driver_filter(&manifests, &fragments, &select);
}

fn parse_id(text: &str) -> Result<u32> {
    let digits = text.trim().trim_start_matches("0x");
    if digits.is_empty() {
        bail!("empty");
    }
    Ok(u32::from_str_radix(digits, 16)?)
}

/// Call before GPUI starts and before any thread does. A GPU the user chose stays
/// chosen.
pub fn follow_compositor() {
    if std::env::var_os(OVERRIDE).is_some() {
        return;
    }
    if std::env::var_os("WAYLAND_DISPLAY").is_some_and(|display| !display.is_empty()) {
        let found = compositor_device().and_then(|device| device.map(|device| {
            let sysfs = sysfs_device(device);
            pci_device_id(&sysfs).map(|id| (sysfs, id))
        }).transpose());
        match found {
            Ok(Some((sysfs, id))) => {
                log::info!("The compositor draws with PCI device {id:04x}; loading only its Vulkan driver");
                if load_only_drivers_for(&sysfs) {
                    return;
                }
            }
            Ok(None) => {
                log::info!("The compositor does not name its GPU; filtering by present DRM drivers");
            }
            Err(error) => {
                log::warn!("Could not find the compositor's GPU: {error:#}");
            }
        }
    }
    load_only_present_drivers();
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sysfs_ids_are_hex() {
        assert_eq!(parse_id("0x1638\n").unwrap(), 0x1638);
        assert_eq!(parse_id("25a2").unwrap(), 0x25a2);
        assert!(parse_id("\n").is_err());
        assert!(parse_id("amd").is_err());
    }

    #[test]
    fn only_the_drawing_gpus_drivers_load_and_only_when_installed() {
        let manifests = ["/usr/share/vulkan/icd.d/nvidia_icd.json".into(), "/usr/share/vulkan/icd.d/radeon_icd.json".into()];
        assert_eq!(driver_select("amdgpu", &manifests).as_deref(), Some("*radeon*,*amd*"));
        assert_eq!(driver_select("nvidia", &manifests).as_deref(), Some("*nvidia*"));
        // Filtering to a driver that is not installed would leave none.
        assert_eq!(driver_select("i915", &manifests), None);
        assert_eq!(driver_select("virtio_gpu", &manifests), None);
    }

    #[test]
    fn system_driver_filter_selects_present_gpus_or_lvp_and_preserves_unknown() {
        let manifests = [
            "/usr/share/vulkan/icd.d/radeon_icd.json".into(),
            "/usr/share/vulkan/icd.d/intel_icd.json".into(),
            "/usr/share/vulkan/icd.d/nvidia_icd.json".into(),
            "/usr/share/vulkan/icd.d/virtio_icd.json".into(),
            "/usr/share/vulkan/icd.d/lvp_icd.json".into(),
        ];
        assert_eq!(system_driver_select(&[], &manifests).as_deref(), Some("*lvp*"));
        assert_eq!(
            system_driver_select(&["amdgpu".into()], &manifests).as_deref(),
            Some("*radeon*,*lvp*"),
        );
        assert_eq!(
            system_driver_select(&["virtio-pci".into()], &manifests).as_deref(),
            Some("*virtio*,*lvp*"),
        );
        assert_eq!(
            system_driver_select(&["i915".into(), "nvidia".into()], &manifests).as_deref(),
            Some("*intel*,*nvidia*,*lvp*"),
        );
        // Without lavapipe installed, keep only the present hardware driver.
        let hw_only = ["/usr/share/vulkan/icd.d/radeon_icd.json".into()];
        assert_eq!(
            system_driver_select(&["amdgpu".into()], &hw_only).as_deref(),
            Some("*radeon*"),
        );
        // A present hardware driver with no installed manifest disables filtering.
        assert_eq!(system_driver_select(&["i915".into()], &hw_only), None);
        // Any unrecognized hardware driver disables filtering.
        assert_eq!(system_driver_select(&["panfrost".into()], &manifests), None);
        assert_eq!(system_driver_select(&["amdgpu".into(), "panfrost".into()], &manifests), None);
    }
}
