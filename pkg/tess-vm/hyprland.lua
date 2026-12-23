hl.bind("SUPER + W", hl.dsp.exec_cmd("tess-vm"))

-- A graphics card set aside for machines: programs that open it would keep it from them. Hyprland
-- itself can't, because the card is on another seat. `tess-vm with-card` undoes this for a program.
local function read(path)
    local file = io.open(path, "r")
    local text = file and file:read("a") or ""
    if file then
        file:close()
    end
    return text
end
local conf = read(os.getenv("HOME") .. "/.config/tessos/vm-card.conf")
local address = conf:match("address=([%x:.]+)\n")
local vendor = conf:match("vendor=(0x%x+)\n")
local drivers = {
    ["0x10de"] = "nvidia_icd*,nouveau_icd*",
    ["0x1002"] = "radeon_icd*",
    ["0x8086"] = "intel_icd*,intel_hasvk_icd*",
}
-- Another card may have come into its slot.
if address and drivers[vendor] and read("/sys/bus/pci/devices/" .. address .. "/vendor") == vendor .. "\n" then
    hl.env("TESSOS_VM_CARD", address, true)
    hl.env("VK_LOADER_DRIVERS_DISABLE", drivers[vendor], true)
    if vendor == "0x10de" then
        hl.env("__EGL_VENDOR_LIBRARY_FILENAMES", "/usr/share/glvnd/egl_vendor.d/50_mesa.json", true)
    end
end
