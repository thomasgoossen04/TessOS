//! The words of the tables that the pages are made from, such as page names and the shortcuts of
//! the desktop, as the owner reads them. The tables stay English, since the same words are ids, are
//! searched and are compared, and are translated where they are drawn.

use g1::uic::tr;

/// `english` in the owner's language; a word that no table has stays as it is.
pub(crate) fn in_language(english: &str) -> String {
    match english {
        "Personal" => tr!("Personal"),
        "Hardware" => tr!("Hardware"),
        "System" => tr!("System"),
        "Accounts" => tr!("Accounts"),
        "Appearance" => tr!("Appearance"),
        "Wallpaper" => tr!("Wallpaper"),
        "Bar & dock" => tr!("Bar & dock"),
        "Displays" => tr!("Displays"),
        "Graphics" => tr!("Graphics"),
        "Sound" => tr!("Sound"),
        "Network" => tr!("Network"),
        "VPN" => tr!("VPN"),
        "Bluetooth" => tr!("Bluetooth"),
        "Keyboard & mouse" => tr!("Keyboard & mouse"),
        "Power" => tr!("Power"),
        "Fans" => tr!("Fans"),
        "Memory" => tr!("Memory"),
        "Keybinds" => tr!("Keybinds"),
        "Date & time" => tr!("Date & time"),
        "Default apps" => tr!("Default apps"),
        "Widgets" => tr!("Widgets"),
        "Plugins" => tr!("Plugins"),
        "Syncthing" => tr!("Syncthing"),
        "Tailscale" => tr!("Tailscale"),
        "Music" => tr!("Music"),
        "Updates" => tr!("Updates"),
        "Snapshots" => tr!("Snapshots"),
        "Startup" => tr!("Startup"),
        "AI" => tr!("AI"),
        "About" => tr!("About"),
        "Who can log in, and what they may do." => tr!("Who can log in, and what they may do."),
        "The theme of the whole desktop." => tr!("The theme of the whole desktop."),
        "Pictures, live scenes and videos behind the windows, and icons." => {
            tr!("Pictures, live scenes and videos behind the windows, and icons.")
        }
        "The bar, the taskbar or dock, and where they are." => {
            tr!("The bar, the taskbar or dock, and where they are.")
        }
        "How your monitors are arranged, and the resolution, scale, rotation and OLED protection of each." =>
        {
            tr!(
                "How your monitors are arranged, and the resolution, scale, rotation and OLED protection of each."
            )
        }
        "Which graphics card apps and games use." => tr!("Which graphics card apps and games use."),
        "Where sound plays and records, and how loud." => {
            tr!("Where sound plays and records, and how loud.")
        }
        "Wired and Wi-Fi connections." => tr!("Wired and Wi-Fi connections."),
        "WireGuard and OpenVPN connections." => tr!("WireGuard and OpenVPN connections."),
        "Pairing and connecting Bluetooth devices." => {
            tr!("Pairing and connecting Bluetooth devices.")
        }
        "Keyboard layout, mouse and touchpad." => tr!("Keyboard layout, mouse and touchpad."),
        "The power profile, and when the computer locks and sleeps." => {
            tr!("The power profile, and when the computer locks and sleeps.")
        }
        "How fast each fan runs, and which temperatures decide it." => {
            tr!("How fast each fan runs, and which temperatures decide it.")
        }
        "How full the memory is, and what happens when it runs out." => {
            tr!("How full the memory is, and what happens when it runs out.")
        }
        "The keyboard shortcuts of the desktop." => tr!("The keyboard shortcuts of the desktop."),
        "The time zone, the clock and how it is written." => {
            tr!("The time zone, the clock and how it is written.")
        }
        "Which app opens links and each kind of file." => {
            tr!("Which app opens links and each kind of file.")
        }
        "The clock, Spotlight and Tess." => tr!("The clock, Spotlight and Tess."),
        "Bigger extras that TessOS sets up for you." => {
            tr!("Bigger extras that TessOS sets up for you.")
        }
        "Folders that stay the same on your devices." => {
            tr!("Folders that stay the same on your devices.")
        }
        "Your devices on one network, wherever they are." => {
            tr!("Your devices on one network, wherever they are.")
        }
        "What plays, where it shows, and Spotify." => {
            tr!("What plays, where it shows, and Spotify.")
        }
        "System, TessOS and AUR package updates." => tr!("System, TessOS and AUR package updates."),
        "Earlier states of the system, and going back to one." => {
            tr!("Earlier states of the system, and going back to one.")
        }
        "Secure Boot, and what unlocks the disk." => tr!("Secure Boot, and what unlocks the disk."),
        "AI providers and the models on this computer." => {
            tr!("AI providers and the models on this computer.")
        }
        "This computer's hardware and its TessOS." => {
            tr!("This computer's hardware and its TessOS.")
        }
        "Open a terminal" => tr!("Open a terminal"),
        "Spotlight search" => tr!("Spotlight search"),
        "Tess" => tr!("Tess"),
        "Files" => tr!("Files"),
        "Snipping tool" => tr!("Snipping tool"),
        "Close the window" => tr!("Close the window"),
        "Minimize the window" => tr!("Minimize the window"),
        "Maximize the window" => tr!("Maximize the window"),
        "Fill remaining space" => tr!("Fill remaining space"),
        "Float or tile the window" => tr!("Float or tile the window"),
        "Switch windows" => tr!("Switch windows"),
        "Switch windows backwards" => tr!("Switch windows backwards"),
        "Past notifications" => tr!("Past notifications"),
        "Clipboard history" => tr!("Clipboard history"),
        "Task manager" => tr!("Task manager"),
        "Lock the session" => tr!("Lock the session"),
        "Power menu" => tr!("Power menu"),
        "Log out" => tr!("Log out"),
        "Web browser" => tr!("Web browser"),
        "Links and web pages." => tr!("Links and web pages."),
        "Email" => tr!("Email"),
        "Email addresses on web pages." => tr!("Email addresses on web pages."),
        "File browser" => tr!("File browser"),
        "Folders." => tr!("Folders."),
        "Text" => tr!("Text"),
        "Plain text, notes and settings files." => tr!("Plain text, notes and settings files."),
        "Pictures" => tr!("Pictures"),
        "PNG, JPEG, WebP, GIF and other pictures." => {
            tr!("PNG, JPEG, WebP, GIF and other pictures.")
        }
        "Videos" => tr!("Videos"),
        "MP4, MKV, WebM and other videos." => tr!("MP4, MKV, WebM and other videos."),
        "MP3, FLAC, Ogg and other sound." => tr!("MP3, FLAC, Ogg and other sound."),
        "PDF documents" => tr!("PDF documents"),
        "Archives" => tr!("Archives"),
        "ZIP, 7z, tar and other packed files." => tr!("ZIP, 7z, tar and other packed files."),
        "System logs" => tr!("System logs"),
        "Read the messages of services and other accounts." => {
            tr!("Read the messages of services and other accounts.")
        }
        "Serial devices" => tr!("Serial devices"),
        "Boards such as Arduino, modems and USB serial adapters." => {
            tr!("Boards such as Arduino, modems and USB serial adapters.")
        }
        "Network traffic" => tr!("Network traffic"),
        "Record what goes over the network with Wireshark." => {
            tr!("Record what goes over the network with Wireshark.")
        }
        "Virtual machines" => tr!("Virtual machines"),
        "Manage the system's virtual machines. Gives as much control as an administrator has." => {
            tr!(
                "Manage the system's virtual machines. Gives as much control as an administrator has."
            )
        }
        "Docker" => tr!("Docker"),
        "Run containers. Gives as much control as an administrator has." => {
            tr!("Run containers. Gives as much control as an administrator has.")
        }
        "Automatic" => tr!("Automatic"),
        "Fixed" => tr!("Fixed"),
        "Curves" => tr!("Curves"),
        "Same as" => tr!("Same as"),
        "Highest" => tr!("Highest"),
        "The fan runs as fast as the curve that asks for the most: any of them can turn it up." => {
            tr!(
                "The fan runs as fast as the curve that asks for the most: any of them can turn it up."
            )
        }
        "Lowest" => tr!("Lowest"),
        "The fan runs as fast as the curve that asks for the least: it turns up only when all of them ask for it." =>
        {
            tr!(
                "The fan runs as fast as the curve that asks for the least: it turns up only when all of them ask for it."
            )
        }
        "Average" => tr!("Average"),
        "The fan runs at the average of what the curves ask for." => {
            tr!("The fan runs at the average of what the curves ask for.")
        }
        "Quiet" => tr!("Quiet"),
        "Balanced" => tr!("Balanced"),
        "Cool" => tr!("Cool"),
        "Off until hot" => tr!("Off until hot"),
        "Battery saver" => tr!("Battery saver"),
        "Performance" => tr!("Performance"),
        "Integrated" => tr!("Integrated"),
        "Dedicated" => tr!("Dedicated"),
        "audio-headphones" => tr!("audio-headphones"),
        "audio-headset" => tr!("audio-headset"),
        "Headphones" => tr!("Headphones"),
        "audio-card" => tr!("audio-card"),
        "Speaker" => tr!("Speaker"),
        "input-keyboard" => tr!("input-keyboard"),
        "Keyboard" => tr!("Keyboard"),
        "input-mouse" => tr!("input-mouse"),
        "Mouse" => tr!("Mouse"),
        "input-gaming" => tr!("input-gaming"),
        "Game controller" => tr!("Game controller"),
        "input-tablet" => tr!("input-tablet"),
        "Tablet" => tr!("Tablet"),
        "phone" => tr!("phone"),
        "Phone" => tr!("Phone"),
        "computer" => tr!("computer"),
        "Computer" => tr!("Computer"),
        "Device" => tr!("Device"),
        "Release" => tr!("Release"),
        "Nightly" => tr!("Nightly"),
        "Administrator" => tr!("Administrator"),
        "Standard" => tr!("Standard"),
        "Yes" => tr!("Yes"),
        "No" => tr!("No"),
        "not accepted there" => tr!("not accepted there"),
        "paused there" => tr!("paused there"),
        "General" => tr!("General"),
        "Sharing" => tr!("Sharing"),
        "Advanced" => tr!("Advanced"),
        "Versions" => tr!("Versions"),
        "Ignore patterns" => tr!("Ignore patterns"),
        "Web page" => tr!("Web page"),
        "Connections" => tr!("Connections"),
        "Ignored devices" => tr!("Ignored devices"),
        "Ignored folders" => tr!("Ignored folders"),
        "Live" => tr!("Live"),
        "Wallpaper Engine" => tr!("Wallpaper Engine"),
        "Spotlight" => tr!("Spotlight"),
        "Finds apps, files, settings and more." => tr!("Finds apps, files, settings and more."),
        "The AI that helps with your system." => tr!("The AI that helps with your system."),
        "Its shortcut opens it, Alt+Space unless you changed it." => {
            tr!("Its shortcut opens it, Alt+Space unless you changed it.")
        }
        "Its shortcut opens it, Super+T unless you changed it." => {
            tr!("Its shortcut opens it, Super+T unless you changed it.")
        }
        other => other.to_owned(),
    }
}
