const aptCommand = `curl -fsSL https://jr4dh3y.github.io/boxbox-apt/boxbox-archive-keyring.gpg | sudo tee /usr/share/keyrings/boxbox-archive-keyring.gpg >/dev/null
echo "deb [signed-by=/usr/share/keyrings/boxbox-archive-keyring.gpg] https://jr4dh3y.github.io/boxbox-apt stable main" | sudo tee /etc/apt/sources.list.d/boxbox.list
sudo apt update && sudo apt install boxbox`;

export const targets = [
  {
    id: 'arch',
    label: 'Arch Linux',
    tool: 'AUR',
    note: 'Arch-based Linux · x86_64 · Requires paru',
    command: 'paru -S boxbox-bin',
  },
  { id: 'apt', label: 'Ubuntu & Debian', tool: 'APT', note: 'Ubuntu 24.04+ or Debian 13+ · x64 and ARM64', command: aptCommand },
  {
    id: 'fedora',
    label: 'Fedora',
    tool: 'COPR',
    note: 'Fedora 44 or 45 · x64 and ARM64',
    command: 'sudo dnf copr enable jr4dh3y/boxbox\nsudo dnf install boxbox',
  },
  {
    id: 'windows',
    label: 'Windows',
    tool: 'Scoop',
    note: 'Windows 11 x64 · Run in PowerShell with Scoop installed',
    command: 'scoop bucket add boxbox https://github.com/jR4dh3y/BoxBox\nscoop install boxbox/boxbox',
  },
  {
    id: 'server',
    label: 'Server',
    tool: 'Docker',
    note: 'Self-host on Linux · amd64 and arm64',
    command: '',
  },
];
