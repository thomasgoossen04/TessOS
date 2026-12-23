# Tailscale

`tess-tailscale` is a [plugin](index.md) that puts the owner's devices on one private network with
[Tailscale](https://tailscale.com), wherever they are and without opening ports. The package brings no
program of its own: it depends on Arch's `tailscale`, runs `tailscaled.service` while it is installed,
and its page is part of [Settings](../settings/index.md). A VPN that somebody else runs goes on the
[VPN page](../settings/index.md#vpn) instead.

Turning the plugin off disconnects and keeps the login. Removing it also stops the service.

## Setting it up

*System → Tailscale* has one button, **Log in**. It asks for the password once, to make the owner
Tailscale's operator (`tailscale set --operator`), and opens the page to log in on in the browser. The
page goes on by itself after that. The same account on another device makes the two see each other.

A network with a server of its own, such as Headscale, has its address entered before logging in.

## What the page does

- Connects and disconnects.
- Lists the devices, copies their addresses, sends them files and gets the ones they sent into
  `~/Downloads`. Only the owner's own devices take files.
- **Exit node**: sends all internet traffic through one of the devices.
- Finding devices by name, using networks that others share, blocking incoming connections, and
  logging in with SSH.
- **For your other devices**: makes this computer an exit node, or shares networks it can reach.
  Whoever manages the Tailscale network allows it once, on Tailscale's page of devices.
- Logs out.

## How it works

The page runs the `tailscale` command as the owner and reads `tailscale status --json` and
`tailscale debug prefs` every three seconds while it is shown.

Sharing a network or being an exit node needs the kernel to pass on traffic, so it asks for the
password and writes `/etc/sysctl.d/90-tess-tailscale.conf`. When nothing is shared any more the file
goes, which counts from the next start of the computer: something else, such as virtual machines, may
need it until then.
