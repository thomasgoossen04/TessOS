hl.bind("SUPER + SHIFT + P", hl.dsp.exec_cmd("tess-vault"))
hl.window_rule({ match = { class = "^tess-vault$", title = "^Passwords$" }, float = true, center = true })
hl.window_rule({ match = { class = "^tess-vault$", title = "^Passkey$" }, float = true, center = true })
hl.on("hyprland.start", function()
    hl.exec_cmd("tess-vault start")
end)

-- ssh and git find the keys in the vault here. Another agent that the owner has set up stays.
local socket = os.getenv("XDG_RUNTIME_DIR") .. "/tess-vault/ssh.sock"
local conf = io.open(os.getenv("HOME") .. "/.config/tessos/vault.conf", "r")
local text = conf and conf:read("a") or ""
if conf then
    conf:close()
end
local agent = os.getenv("SSH_AUTH_SOCK") or ""
if agent == "" or agent == socket then
    local on = text:match("\nssh = yes\n") and text:match("\nemail = %S")
    hl.env("SSH_AUTH_SOCK", on and socket or "")
end
