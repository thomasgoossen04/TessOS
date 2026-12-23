# Syncthing

`tess-syncthing` is a [plugin](index.md) that keeps folders the same on the owner's devices with
[Syncthing](https://syncthing.net), without a cloud in between. The package brings no program of its
own: it depends on Arch's `syncthing`, and its page is part of [Settings](../settings/index.md), there
while the plugin is installed.

Turning the plugin on starts Syncthing's user service, `syncthing.service`, which then starts at every
login. Where `syncthing@USER.service` already runs for the owner, it is left as it is. Turning the
plugin off stops the user service. The folders, the devices and Syncthing's settings in
`~/.local/state/syncthing` stay, also when the plugin is removed.

## Setting it up

*System → Syncthing* begins with three steps while there is no other device or no folder:

1. Get Syncthing on the other device. On TessOS it is this plugin.
2. Connect the two. Each needs the other's ID, which **Show ID** has as text and as a QR code. When
   the other device asks first, the page offers to add it.
3. Choose a folder and share it. The other device is asked whether it wants it.

## What the page does

It does what Syncthing's own web page does:

- **Folders** and **Other devices** show their state, and unfold for the details: files, scans,
  addresses, speeds, and what is still to get, failed or changed here. Pausing, scanning, overriding
  and reverting are there too, after a question where files can be lost.
- Adding and editing a folder: sharing, encryption passwords for devices that may only store it, old
  versions, ignore patterns, the direction it syncs in, scans, permissions, ownership and extended
  attributes.
- Adding and editing a device: devices on the network to pick from, introducers, addresses,
  compression, limits and untrusted devices.
- Offers of other devices, to accept, dismiss or always ignore.
- **Versions** of a folder brings back old files, one by one or the newest or oldest of all, within
  the dates that were given.
- **Settings** has the name, defaults, limits, connections, the web page's address and password, and
  what is ignored. **All settings** has every setting by Syncthing's own name for it.
- Recent changes, the log with its levels, a support bundle in `~/Downloads`, restarting and shutting
  down.

**Web page** opens Syncthing's own, which works beside this one. Its login is only for the web page;
Settings needs none. Syncthing is updated with the system.

An encrypted folder can only be chosen as such when it is added.

## How it works

The page talks to Syncthing's REST API with the address and key from Syncthing's `config.xml`, which
only the owner can read. Every three seconds while it is shown it asks for the events since the last
time, and reads again only the folders those are about.

A change reads the configuration, edits that and writes it back, so what the web page or another
device changed meanwhile stays. Syncthing checks it, and what it refuses is shown above the editor,
which stays open. A new folder with ignore patterns is added paused and starts once they are in place,
so nothing it should leave out is ever sent.

With **Use HTTPS**, or on a Unix socket, the requests go through `curl`, which gets the key and the
settings through a pipe. The certificate isn't checked then: it is one Syncthing made for itself.
