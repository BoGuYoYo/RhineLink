# Third-Party Components & Licenses

RhineLink orchestrates the following external components as independent OS processes (mere aggregation; no source modification or static linking):

1. **Sunshine** (Host Streaming Server)
   - License: GNU General Public License v3.0 (GPLv3) — full text included as `bundled-runtime/GPL-3.0.txt` in All-in-One offline builds
   - Source: https://github.com/SunshineStream/Sunshine

2. **Moonlight Qt** (Streaming Client)
   - License: GNU General Public License v3.0 (GPLv3) — full text included as `bundled-runtime/GPL-3.0.txt` in All-in-One offline builds
   - Source: https://github.com/moonlight-stream/moonlight-qt

3. **EasyTier** (Decentralized P2P Mesh VPN, default built-in zero-install engine)
   - License: Apache License 2.0 (includes precompiled Wintun driver DLL from WireGuard, GPLv2 / https://www.wintun.net)
   - Source: https://github.com/EasyTier/EasyTier

4. **Tailscale** (Optional WireGuard Mesh VPN)
   - License: BSD 3-Clause License (client)
   - Source: https://github.com/tailscale/tailscale

In All-in-One offline NSIS installers, exact bundled versions, official download origins, and SHA-256 digests are recorded in `bundled-runtime/BUNDLE_MANIFEST.json`. RhineLink communicates with these components solely across standard OS process boundaries and local APIs.
