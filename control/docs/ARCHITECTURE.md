# Clean-room architecture

This is the plan from the earlier study, kept as it was written. The firmware that is in use is in
[io-local/](../../io-local/README.md), and it was not built from this plan.

## Boundaries

- **Firmware:** minimal display, audio, input, BLE/RNLink, and OTA services written from scratch. Stock audio/BTH/APC1/OTA cores are preserved initially; only the AP is a candidate for replacement after exact-base and recovery gates pass.
- **Cloud AI:** the desktop relay calls Claude with the user's API key. The firmware/app never needs the key.
- **Storage:** logs and answers are stored locally on the desktop and read back through the same Tailscale relay.
- **Transport:** Tailscale HTTPS to the existing relay (`/api/ask`, `/api/transcribe`, `/api/glance`).

## Next steps at that time

1. Finish mapping `rayneo_app` and `rnlink` in `nuttx_ap.bin` to identify the smallest hardware call surface.
2. Implement host-testable Rust modules for RNLink framing and the Tailscale client.
3. Keep all firmware work read-only until an exact 1.0.8.22 OTA/dump and recovery path are proven.
