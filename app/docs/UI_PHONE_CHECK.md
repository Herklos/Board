# HBoard phone check

Use a phone connected to the same tailnet as the daemon host and a test project with a few records, a pending approval and a hold. Start from the repository root with HBoard and `app/dist` built. Stop any running daemon before changing its listen address. Keep the same `HOME`, project configuration and device database for the whole check.

## Start the daemon and pair

Run this in both fish terminals on the daemon host. If Tailscale provides its CLI under a different path, use that executable for `ip -4`.

```fish
set -gx PATH (realpath target/debug) $PATH
set bundle (realpath app/dist)
set phone_ip (tailscale ip -4)
set phone_origin "http://$phone_ip:7878"
set host_origin http://127.0.0.1:7878
set log_file "$HOME/.hboard/phone-check.jsonl"
printf 'Phone origin %s\n' "$phone_origin"
```

1. In `~/.hboard/daemon.yaml`, set `listen: 127.0.0.1:7878` and set `public_url` to the phone origin printed above. Keep your existing project settings. The CLI authenticates with the file secret over loopback, and `public_url` tells it which address to put in the link. If the phone uses a working tailnet hostname or HTTPS endpoint, set `public_url` to the exact origin it opens, including any non-default port.
2. Start the loopback daemon in the first terminal.

   ```fish
   hboard daemon --check
   env HBOARD_APP_DIR="$bundle" HBOARD_LOG_FILE="$log_file" hboard daemon
   ```

3. In the second terminal, mint the link. Keep it private. When `qrencode` is unavailable, the CLI still prints the link.

   ```fish
   hboard pair --qr --label phone-check --url "$host_origin"
   ```

4. Stop the loopback daemon with Ctrl-C. Set `listen` to the printed tailnet IP followed by `:7878`, keep `public_url`, and run the same daemon commands in the first terminal. Scan the QR or open the private link on the phone within five minutes of minting it. Tap **Pair** and check that the browser opens `/app/` with the project visible. If the code expires, repeat the loopback minting step.

## Check the screens

- At a 360 CSS-pixel viewport, use **Needs you**, **Board**, **New item** and **Devices**. Record the actual viewport width if your phone differs.
- Open an approval and a hold. Read their titles and notes and check the back link and decision controls. Use the test project if you submit a decision.
- Check Board status filtering, a record detail’s steps or verdicts, the New item form with the keyboard open, and your `phone-check` entry in Devices. Scroll each screen and check for clipped text, overlapping controls and page-wide horizontal scrolling.
- Set the browser’s page zoom to 200% and repeat the navigation, form and decision checks. Confirm the focused field, back link and submit action remain reachable. If the browser only offers text zoom or pinch zoom, record the mode you used.

## Revoke and check sign-in

Stop the tailnet daemon, set its listen address back to `127.0.0.1:7878`, and start it with the same commands and `HOME`. Copy the full ID for `phone-check` from the list and revoke it.

```fish
hboard devices list --url "$host_origin"
read -P 'Full device ID for phone-check: ' device_id
hboard devices revoke "$device_id" --url "$host_origin"
```

Stop the loopback daemon, restore the tailnet listen address and restart. Reload `/app/` on the phone. Expect **Sign in**, “Your device session has ended,” and instructions to pair again. Restore your original daemon settings after the check.

## Report a bug

Include the screen and steps, expected and actual behavior, timestamp with time zone, HBoard version, phone OS and browser, viewport width and zoom mode. Attach a screenshot with credentials cropped out. From the daemon log, attach the nearby `listening`, `pair_code_created`, `device_paired` and `device_revoked` entries when relevant, plus any warnings or errors around the failure.

```fish
tail -n 50 "$log_file"
```

Review excerpts before sending them. Keep the cookie, UI secret, pairing URL or QR, and any tokens private.

## Checks left for the owner

Physical phone pairing, camera QR scanning, two-device tailnet connectivity, mobile-browser cookie behavior, the 360 px and 200% zoom walkthroughs, the phone keyboard and touch targets, and revocation as seen on the phone are unverified. A tailnet hostname or HTTPS front end also needs a check if you use one.
