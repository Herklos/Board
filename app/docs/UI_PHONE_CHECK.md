# HBoard phone check

Use a phone connected to the same tailnet as the daemon host and a test project with a few records, a pending approval and a hold. Start from the repository root with HBoard and `app/dist` built. Stop any running daemon before changing its listen address. Keep the same `HOME`, project configuration and device database for the whole check.

## Start one daemon

Run these commands in fish on the daemon host. If Tailscale provides its CLI under a different path, use that executable for `ip -4`.

```fish
set -gx PATH (realpath target/debug) $PATH
set bundle (realpath app/dist)
set phone_ip (tailscale ip -4)
set phone_origin "http://$phone_ip:7878"
set host_origin http://127.0.0.1:7878
set log_file "$HOME/.hboard/phone-check.jsonl"
printf 'Phone origin %s\n' "$phone_origin"
```

In `~/.hboard/daemon.yaml`, keep your project settings and set these three top-level keys. Substitute the phone origin printed above for `public_url`. If the phone uses a tailnet hostname or HTTPS endpoint, use the exact origin it opens, including any non-default port.

```yaml
listen: 0.0.0.0:7878
listen_all_interfaces: true
public_url: http://<tailnet-address-of-the-host>:7878
```

```fish
hboard daemon --check
env HBOARD_APP_DIR="$bundle" HBOARD_LOG_FILE="$log_file" hboard up
```

Check that `hboard up` prints the phone origin. Keep this daemon running for pairing, the phone checks and revocation.

## Confirm schema and backup

The current database schema is 7. Before upgrading an existing non-empty database, the daemon writes a consistent copy alongside it. For `board.db` the name is `board.db.pre-v<N>.bak`, where `<N>` is the version before the upgrade. For example, an upgrade from schema 6 creates `board.db.pre-v6.bak`. Fresh and already-current databases do not produce a new copy.

```fish
hboard doctor
```

For the test project, look for `db integrity ok` and `schema version 7 <= binary 7`. If this was an upgrade, check for the `pre-migration backup` info line and confirm the named file exists beside the project database. Keep it through the first successful paired session and Board load on the phone.

## Pair from the host

```fish
hboard pair --qr --label phone-check --url "$host_origin"
```

This command uses loopback on the host. The link it prints uses `public_url`. Keep the link and QR private. If `qrencode` is unavailable, the CLI still prints the link.

Scan the QR or open the private link on the phone within five minutes. Tap **Pair** and check that the browser opens `/app/` with the project visible. If the code expires, run the same pairing command again.

## Check the screens

- On the phone, type the daemon’s bare address. Check that `/` redirects to `/app/` and opens the app.
- After signing in, open `/legacy` on the same daemon and check that it shows the server-rendered board.
- At a 360 CSS-pixel viewport, use **Needs you**, **Board**, **New item** and **Devices**. Record the actual viewport width if your phone differs.
- Open an approval and a hold. Read their titles and notes and check the back link and decision controls. Use the test project if you submit a decision.
- Check Board status filtering, a record detail’s steps or verdicts, the New item form with the keyboard open, and your `phone-check` entry in Devices. Scroll each screen and check for clipped text, overlapping controls and page-wide horizontal scrolling.
- Set the browser’s page zoom to 200% and repeat the navigation, form and decision checks. Confirm the focused field, back link and submit action remain reachable. If the browser only offers text zoom or pinch zoom, record the mode you used.

## Revoke and check sign-in

From the daemon host, use the same loopback URL to list and revoke the phone’s device session. Copy the full ID for `phone-check` from the list.

```fish
hboard devices list --url "$host_origin"
read -P 'Full device ID for phone-check: ' device_id
hboard devices revoke "$device_id" --url "$host_origin"
```

Reload `/app/` on the phone with the same daemon running. Expect **Sign in**, “Your device session has ended,” and instructions to pair again. Restore your original daemon settings after the check.

## Report a bug

Include the screen and steps, expected and actual behavior, timestamp with time zone, HBoard version, phone OS and browser, viewport width and zoom mode. Attach a screenshot with credentials cropped out. From the daemon log, attach the nearby `listening`, `pair_code_created`, `device_paired` and `device_revoked` entries when relevant, plus any warnings or errors around the failure.

```fish
tail -n 50 "$log_file"
```

Review excerpts before sending them. Keep the cookie, UI secret, pairing URL or QR, and any tokens private.

## Checks left for the owner

Physical phone pairing, camera QR scanning, two-device tailnet connectivity, mobile-browser cookie behavior, the 360 px and 200% zoom walkthroughs, the phone keyboard and touch targets, and revocation as seen on the phone are unverified. A tailnet hostname or HTTPS front end also needs a check if you use one.
