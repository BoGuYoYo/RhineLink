# Third-Party Components & Licenses

RhineLink orchestrates the following independently installed external programs via CLI / local HTTP API without linking or embedding their source code or binaries:

1. **Sunshine** (Host Streaming Server)
   - License: GNU General Public License v3.0 (GPLv3)
   - Source: https://github.com/LizardByte/Sunshine

2. **Moonlight Qt** (Streaming Client)
   - License: GNU General Public License v3.0 (GPLv3)
   - Source: https://github.com/moonlight-stream/moonlight-qt

3. **Tailscale** (WireGuard Mesh VPN)
   - License: BSD 3-Clause License (client)
   - Source: https://github.com/tailscale/tailscale

Users install these components separately (either manually or via winget / official installers). RhineLink communicates with them solely across standard OS process boundaries and local APIs.
