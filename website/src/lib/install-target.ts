export function installTarget(agent: string) {
  if (/Android|CrOS|iPhone|iPad|Windows Phone/i.test(agent)) return 'choose';
  if (/\bWindows\b|Win64|Win32/i.test(agent)) return 'windows';
  if (/\b(Linux|Ubuntu|Debian|Fedora|ArchLinux|Manjaro|CachyOS|EndeavourOS|Garuda|Kubuntu|Xubuntu|LinuxMint|Pop!_OS)\b/i.test(agent)) return 'arch';
  return 'choose';
}
