// Title bars for TessOS's floating layout. It only draws and handles the bar: the look comes from
// files in ~/.config/tessos/titlebar, which tess-ui renders from a g1-uic theme.
//
// Adapted from hyprbars in https://github.com/hyprwm/hyprland-plugins (see LICENSE).

#define WLR_USE_UNSTABLE

#include <hyprland/src/desktop/state/FocusState.hpp>
#include <hyprland/src/desktop/state/ViewHitTester.hpp>
#include <hyprland/src/desktop/state/ViewState.hpp>
#include <hyprland/src/desktop/state/WindowState.hpp>
#include <hyprland/src/desktop/view/window/Window.hpp>
#include <hyprland/src/desktop/view/window/WindowEffectsController.hpp>
#include <hyprland/src/desktop/view/window/WindowPresentation.hpp>
#include <hyprland/src/config/ConfigValue.hpp>
#include <hyprland/src/config/shared/actions/ConfigActions.hpp>
#include <hyprland/src/devices/IPointer.hpp>
#include <hyprland/src/event/EventBus.hpp>
#include <hyprland/src/layout/LayoutManager.hpp>
#include <hyprland/src/managers/SeatManager.hpp>
#include <hyprland/src/managers/fullscreen/FullscreenController.hpp>
#include <hyprland/src/managers/input/InputManager.hpp>
#include <hyprland/src/plugins/PluginAPI.hpp>
#include <hyprland/src/protocols/LayerShell.hpp>
#include <hyprland/src/protocols/core/Compositor.hpp>
#include <hyprland/src/render/OpenGL.hpp>
#include <hyprland/src/render/Renderer.hpp>
#include <hyprland/src/render/decorations/DecorationPositioner.hpp>
#include <hyprland/src/render/decorations/IHyprWindowDecoration.hpp>
#include <hyprland/src/render/pass/PassElement.hpp>
#include <hyprland/src/render/pass/SurfacePassElement.hpp>
#include <hyprland/src/state/MonitorState.hpp>

#include <cairo/cairo.h>
#include <lua.hpp>

#include <algorithm>
#include <array>
#include <chrono>
#include <cstdlib>
#include <fstream>
#include <sstream>
#include <vector>

using namespace Render::GL;

namespace {

// Logical pixels. The files tess-ui writes are twice as large.
constexpr double BUTTON  = 18;
constexpr double GAP     = 8;
constexpr double PADDING = 10;
enum Button { CLOSE, MAXIMIZE, MINIMIZE, BUTTON_COUNT };

// The tag of windows that draw their own bar. tess-shell's session.lua gives it to known programs.
constexpr const char* OWN_BAR = "tess-own-bar";
constexpr uint32_t    LEFT    = 0x110;

struct SImage {
    std::string          file;
    Vector2D             size; // logical
    SP<Render::ITexture> texture;
    bool                 tried = false;
};

struct SStyle {
    int         height   = 30;
    CHyprColor  fill     = CHyprColor{0xff1c1c28};
    CHyprColor  text     = CHyprColor{0xffe8e4f0};
    CHyprColor  inactive = CHyprColor{0xffc4c0d4};
    std::string font     = "Sans";
    int         textSize = 11;
    int         weight   = 400;
    bool        italic   = false;
    bool        center   = false;
    bool        buttonsLeft = false;
    // A translucent fill blurs what is behind the bar, as the theme's cards do.
    bool        blur        = false;
    SImage      background{"background"};
    SImage      close{"close"}, closeHover{"close-hover"}, maximize{"maximize"}, maximizeHover{"maximize-hover"};
    SImage      minimize{"minimize"}, minimizeHover{"minimize-hover"}, ornament{"ornament"};
};

class CTitleBar;

HANDLE                       handle = nullptr;
SStyle                       style;
// The OLED monitors on which windows without focus have dark bars.
std::vector<std::string>     dimMonitors;
std::vector<WP<CTitleBar>>   bars;
std::vector<CHyprSignalListener> listeners;
bool                         leftHeld = false;

std::string styleDir() {
    const char* home = std::getenv("HOME");
    return std::string{home ? home : ""} + "/.config/tessos/titlebar/";
}

// `#rrggbb` or `#rrggbbaa`; anything else leaves the color as it was.
void parseColor(const std::string& value, CHyprColor& color) {
    if ((value.size() != 7 && value.size() != 9) || value[0] != '#' || value.find_first_not_of("0123456789abcdefABCDEF", 1) != std::string::npos)
        return;
    const auto rgb   = std::stoull(value.substr(1, 6), nullptr, 16);
    const auto alpha = value.size() == 9 ? std::stoull(value.substr(7, 2), nullptr, 16) : 0xffULL;
    color            = CHyprColor{(alpha << 24) | rgb};
}

void parseNumber(const std::string& value, int& number, int low, int high) {
    int parsed = 0;
    if (std::istringstream{value} >> parsed)
        number = std::clamp(parsed, low, high);
}

void loadStyle() {
    SStyle        next;
    std::ifstream file{styleDir() + "style"};
    for (std::string line; std::getline(file, line);) {
        const auto split = line.find('=');
        if (split == std::string::npos)
            continue;
        const auto key = line.substr(0, split), value = line.substr(split + 1);
        if (key == "height")
            parseNumber(value, next.height, 16, 96);
        else if (key == "text_size")
            parseNumber(value, next.textSize, 6, 48);
        else if (key == "weight")
            parseNumber(value, next.weight, 100, 1000);
        else if (key == "italic")
            next.italic = value == "true";
        else if (key == "fill")
            parseColor(value, next.fill);
        else if (key == "text")
            parseColor(value, next.text);
        else if (key == "inactive_text")
            parseColor(value, next.inactive);
        else if (key == "font")
            next.font = value;
        else if (key == "align")
            next.center = value == "center";
        else if (key == "buttons")
            next.buttonsLeft = value == "left";
        else if (key == "blur")
            next.blur = value == "true";
    }
    style = std::move(next);

    // One connector a line, such as DP-1.
    std::vector<std::string> names;
    std::ifstream            dims{styleDir() + "dim"};
    for (std::string line; names.size() < 32 && std::getline(dims, line);) {
        if (!line.empty())
            names.push_back(line);
    }
    dimMonitors = std::move(names);
}

// An image file is "width height\n" and then premultiplied BGRA rows, cairo's ARGB32.
SP<Render::ITexture> texture(SImage& image) {
    if (image.tried)
        return image.texture;
    image.tried = true;

    std::ifstream file{styleDir() + image.file, std::ios::binary};
    int           width = 0, height = 0;
    if (!(file >> width >> height) || file.get() != '\n' || width < 1 || height < 1 || width > 4096 || height > 512)
        return nullptr;
    std::vector<unsigned char> pixels(static_cast<size_t>(width) * height * 4);
    if (!file.read(reinterpret_cast<char*>(pixels.data()), pixels.size()))
        return nullptr;
    size_t alpha = 3;
    while (alpha < pixels.size() && pixels[alpha] == 0)
        alpha += 4;
    if (alpha >= pixels.size())
        return nullptr;

    const auto surface = cairo_image_surface_create_for_data(pixels.data(), CAIRO_FORMAT_ARGB32, width, height, width * 4);
    if (cairo_surface_status(surface) == CAIRO_STATUS_SUCCESS) {
        image.texture = g_pHyprRenderer->createTexture(surface);
        image.size    = Vector2D{width / 2.0, height / 2.0};
    }
    cairo_surface_destroy(surface);
    return image.texture;
}

bool drawsOwnBar(PHLWINDOW window) {
    return window && window->m_ruleApplicator->m_tagKeeper.isTagged(OWN_BAR);
}

bool decorated(PHLWINDOW window) {
    return validMapped(window) && window->m_ruleApplicator->decorate().valueOrDefault() && !drawsOwnBar(window);
}

void minimize(PHLWINDOW window) {
    if (!validMapped(window) || !window->m_workspace)
        return;
    if (const auto id = window->m_workspace->numberedID())
        (void)Config::Actions::moveToWorkspace("special:tess-minimized-" + std::to_string(*id), true, window);
}

// Whether CTopCorners squares this window's top corners, and not the bar's pass. A window that is
// blurred needs it: Hyprland lays the blur over whatever is under the window, so on the soft edge
// of the rounding a copy from under the window shows the blur as an arc.
bool cornersGoOver(Render::CRenderContext& ctx, PHLWINDOW window, float a, const Render::SWindowRenderPresentation& presentation) {
    static auto blurOn = CConfigValue<Config::INTEGER>("decoration:blur:enabled");
    return style.blur && *blurOn && style.fill.a * a < 1.F && !ctx.m_renderingSnapshot && !window->effects().hasActiveTransformers() && window->shouldBlur(presentation);
}

// Whether Hyprland blurs only the wallpaper behind this window, once. Its bar then does the same.
bool blurIsCached(Render::CRenderContext& ctx, PHLWINDOW window) {
    return window && g_pHyprRenderer->shouldUseNewBlurOptimizations(ctx, nullptr, window);
}

class CTitleBar : public IHyprWindowDecoration {
  public:
    CTitleBar(PHLWINDOW window) : IHyprWindowDecoration(window), m_window(window), m_ownBar(drawsOwnBar(window)) {
        listeners_[0] = Event::bus()->m_events.input.mouse.button.listen([this](IPointer::SButtonEvent e, Event::SCallbackInfo& info) { onButton(info, e); });
        listeners_[1] = Event::bus()->m_events.input.mouse.move.listen([this](Vector2D, Event::SCallbackInfo&) { onMove(); });
        // Hyprland drops these. Only a program with buttons of its own is known to mean it: games
        // ask when they lose focus.
        listeners_[2] = window->backend().m_events.stateRequest.listen([this](const Desktop::View::SBackendStateRequest& request) {
            if (m_ownBar && request.minimized.value_or(false))
                minimize(m_window.lock());
        });
        if (const auto monitor = window->m_monitor.lock())
            monitor->m_scheduledRecalc = true;
    }

    virtual ~CTitleBar() {
        std::erase(bars, m_self);
    }

    SDecorationPositioningInfo getPositioningInfo() override {
        SDecorationPositioningInfo info;
        info.policy         = DECORATION_POSITION_STICKY;
        info.edges          = DECORATION_EDGE_TOP;
        // Above the border's 10000, so the border and the shadow go around bar and window
        // together, like the outline of the theme's cards.
        info.priority       = 10005;
        info.reserved       = true;
        info.desiredExtents = {{0, m_ownBar ? 0 : style.height}, {0, 0}};
        return info;
    }

    void onPositioningReply(const SDecorationPositioningReply& reply) override {
        m_box = reply.assignedGeometry;
    }

    void draw(Render::CRenderContext& ctx, PHLMONITOR, const float& a, const Render::SWindowRenderPresentation&) override;

    eDecorationType getDecorationType() override {
        return DECORATION_CUSTOM;
    }
    eDecorationLayer getDecorationLayer() override {
        return DECORATION_LAYER_UNDER;
    }
    uint64_t getDecorationFlags() override {
        return DECORATION_ALLOWS_MOUSE_INPUT | DECORATION_PART_OF_MAIN_WINDOW;
    }
    std::string getDisplayName() override {
        return "TessTitleBar";
    }
    void updateWindow(PHLWINDOW) override {
        damageEntire();
    }
    void damageEntire() override {
        auto box = boxGlobal();
        if (const auto window = m_window.lock(); validMapped(window))
            box.h += window->presentation().rounding();
        g_pHyprRenderer->damageBox(box);
    }

    void reload() {
        m_titleTexture = nullptr;
        g_pDecorationPositioner->repositionDeco(this);
        damageEntire();
    }

    void rulesChanged() {
        const bool ownBar = drawsOwnBar(m_window.lock());
        if (ownBar == m_ownBar)
            return;
        damageEntire();
        m_ownBar = ownBar;
        reload();
    }

    PHLWINDOW owner() {
        return m_window.lock();
    }

    CBox boxGlobal() {
        const auto window = m_window.lock();
        if (!validMapped(window))
            return {};
        CBox box = m_box;
        box.translate(g_pDecorationPositioner->getEdgeDefinedPoint(DECORATION_EDGE_TOP, window));
        const auto workspace = window->m_workspace;
        if (workspace && !(window->m_state & Desktop::View::WINDOW_STATE_PINNED))
            box.translate(workspace->m_renderOffset->value());
        return box;
    }

    void render(Render::CRenderContext& ctx, PHLMONITOR monitor, float a, bool cornersOver);

    WP<CTitleBar> m_self;

  private:
    CBox buttonBox(const CBox& bar, int index) const {
        if (style.buttonsLeft && index != CLOSE)
            index = index == MAXIMIZE ? MINIMIZE : MAXIMIZE;
        const double offset = PADDING + index * (BUTTON + GAP);
        const double x      = style.buttonsLeft ? offset : bar.w - offset - BUTTON;
        return {x, (bar.h - BUTTON) / 2.0, BUTTON, BUTTON};
    }

    Vector2D cursor() {
        return g_pInputManager->getMouseCoordsInternal() - boxGlobal().pos();
    }

    int buttonAt(const Vector2D& at) {
        const auto bar = boxGlobal();
        for (int i = 0; i < BUTTON_COUNT; ++i) {
            const auto box = buttonBox(bar, i);
            if (VECINRECT(at, box.x - GAP / 2, 0, box.x + box.w + GAP / 2, bar.h))
                return i;
        }
        return -1;
    }

    // Whether a press at the cursor is meant for this bar and not something above it.
    bool reachable() {
        const auto window = m_window.lock();
        if (!validMapped(window) || (g_pSeatManager->m_seatGrab && !g_pSeatManager->m_seatGrab->accepts(window->wlSurface()->resource())))
            return false;
        const auto mouse   = g_pInputManager->getMouseCoordsInternal();
        const auto monitor = Desktop::focusState()->monitor();
        if (!monitor)
            return false;
        Desktop::CViewHitTester hits{*Desktop::viewState()};
        const auto under = hits.windowAt(mouse, Desktop::View::RESERVED_EXTENTS | Desktop::View::INPUT_EXTENTS | Desktop::View::ALLOW_FLOATING);
        if (under != window && (window != Desktop::focusState()->window() || under))
            return false;
        PHLLS    surface;
        Vector2D local;
        for (const auto layer : {ZWLR_LAYER_SHELL_V1_LAYER_TOP, ZWLR_LAYER_SHELL_V1_LAYER_OVERLAY}) {
            hits.layerSurfaceAt(mouse, &monitor->m_layerSurfaceLayers[layer], &local, &surface);
            if (surface)
                return false;
        }
        return true;
    }

    void toggleMaximize() {
        const auto window = m_window.lock();
        const bool maximized = Fullscreen::controller()->isFullscreen(window, Fullscreen::FSMODE_MAXIMIZED);
        (void)Config::Actions::fullscreenWindow(maximized ? Fullscreen::FSMODE_NONE : Fullscreen::FSMODE_MAXIMIZED, false, window);
    }

    void onButton(Event::SCallbackInfo& info, const IPointer::SButtonEvent& e) {
        // The release belongs to whoever took the press, wherever the cursor went.
        if (e.state != WL_POINTER_BUTTON_STATE_PRESSED) {
            if (!m_pressed)
                return;
            info.cancelled = true;
            m_pressed      = false;
            m_dragPending  = false;
            if (m_dragging) {
                m_dragging = false;
                g_layoutManager->endDragTarget();
            }
            return;
        }

        // Left button only; Super with a drag stays Hyprland's.
        if (m_ownBar || e.button != LEFT || !reachable())
            return;

        const auto window = m_window.lock();
        const auto at     = cursor();
        const auto bar    = boxGlobal();

        // Hyprland measures its resize band from the window's content, so above the bar it is
        // the bar that has to start the resize.
        static auto resizeOnBorder = CConfigValue<Config::INTEGER>("general:resize_on_border");
        static auto extendGrab     = CConfigValue<Config::INTEGER>("general:extend_border_grab_area");
        const double grab          = window->presentation().borderSize() + *extendGrab;
        const bool  topEdge        = *resizeOnBorder && window->isFloating() && !Fullscreen::controller()->isFullscreen(window) && at.y < 0 && at.y >= -grab &&
            at.x >= -grab && at.x < bar.w + grab;

        if (!topEdge && !VECINRECT(at, 0, 0, bar.w, bar.h - 1))
            return;
        if (!topEdge && window->hasPopupAt(at + bar.pos()))
            return;

        if (Desktop::focusState()->window() != window)
            Desktop::focusState()->fullWindowFocus(window, Desktop::FOCUS_REASON_CLICK);
        if (window->isFloating())
            Desktop::windowState()->raise(window);
        // Windows above a maximized one stay there; tess-shell's stacking.lua puts them behind it.
        if (Fullscreen::controller()->isFullscreen(window))
            HyprlandAPI::invokeHyprctlCommand("eval", "if tess_raise then tess_raise(hl.get_active_window()) end");
        info.cancelled = true;
        m_pressed      = true;

        if (topEdge) {
            g_layoutManager->beginDragTarget(window->layoutTarget(), MBIND_RESIZE);
            m_dragging = true;
            return;
        }
        switch (buttonAt(at)) {
            case CLOSE: (void)Config::Actions::closeWindow(window); return;
            case MAXIMIZE: toggleMaximize(); return;
            case MINIMIZE: minimize(window); return;
        }

        const auto now = std::chrono::steady_clock::now();
        if (now - m_lastPress < std::chrono::milliseconds{400}) {
            toggleMaximize();
            m_lastPress = {};
        } else {
            m_lastPress   = now;
            m_dragPending = true;
        }
    }

    void onMove() {
        const auto window = m_window.lock();
        if (!validMapped(window) || m_ownBar)
            return;
        if (m_dragPending) {
            m_dragPending = false;
            m_dragging    = true;
            g_layoutManager->beginDragTarget(window->layoutTarget(), MBIND_MOVE);
        }
        const auto at    = cursor();
        const int  hover = VECINRECT(at, 0, 0, boxGlobal().w, boxGlobal().h) ? buttonAt(at) : -1;
        if (hover != m_hover) {
            m_hover = hover;
            damageEntire();
        }
    }

    PHLWINDOWREF         m_window;
    CBox                 m_box;
    SP<Render::ITexture> m_titleTexture;
    std::string          m_title;
    CHyprColor           m_titleColor;
    int                  m_titleWidth = 0, m_titlePoints = 0;
    bool                 m_pressed = false, m_dragPending = false, m_dragging = false;
    int                  m_hover = -1;
    std::chrono::steady_clock::time_point m_lastPress{};
    bool                 m_ownBar = false;
    CHyprSignalListener  listeners_[3];
};

class CTitleBarPass : public IPassElement {
  public:
    CTitleBarPass(CTitleBar* bar, float a, bool cornersOver) : m_bar(bar), m_a(a), m_cornersOver(cornersOver) {}

    std::vector<UP<IPassElement>> draw(Render::CRenderContext& ctx) override {
        m_bar->render(ctx, ctx.m_data.pMonitor.lock(), m_a, m_cornersOver);
        return {};
    }
    bool needsLiveBlur(Render::CRenderContext& ctx) override {
        return blurs() && !blurIsCached(ctx, m_bar->owner());
    }
    bool needsPrecomputeBlur(Render::CRenderContext& ctx) override {
        return blurs() && blurIsCached(ctx, m_bar->owner());
    }
    std::optional<CBox> boundingBox(Render::CRenderContext& ctx) override {
        auto box = m_bar->boxGlobal();
        if (const auto window = m_bar->owner(); validMapped(window))
            box.h += window->presentation().rounding();
        // Some slack, or occlusion culls too much.
        return box.translate(-ctx.m_data.pMonitor->m_position).expand(10);
    }
    const char* passName() override {
        return "CTitleBarPass";
    }
    ePassElementType type() override {
        return EK_CUSTOM;
    }

  private:
    bool blurs() const {
        static auto blurOn = CConfigValue<Config::INTEGER>("decoration:blur:enabled");
        return style.blur && *blurOn && style.fill.a * m_a < 1.F;
    }

    CTitleBar* m_bar;
    float      m_a;
    bool       m_cornersOver;
};

void CTitleBar::draw(Render::CRenderContext& ctx, PHLMONITOR, const float& a, const Render::SWindowRenderPresentation& presentation) {
    const auto window = m_window.lock();
    if (!decorated(window))
        return;
    Render::IHyprRenderer::addPassElement(ctx, makeUnique<CTitleBarPass>(this, a, cornersGoOver(ctx, window, a, presentation)));
}

// One of the window's surfaces again, without rounding and only inside a corner.
class CCornerPass : public CSurfacePassElement {
  public:
    // `corner` is in the monitor's logical coordinates.
    CCornerPass(const SRenderData& data, const CBox& corner) : CSurfacePassElement(data), m_corner(corner) {}

    std::optional<CBox> boundingBox(Render::CRenderContext&) override {
        return m_corner;
    }
    // It covers the corner only, so the window under it must not be skipped.
    CRegion opaqueRegion(Render::CRenderContext&) override {
        return {};
    }
    // The window itself tells the program whether its surface was shown.
    void discard(Render::CRenderContext&) override {}
    const char* passName() override {
        return "CTessCornerPass";
    }

  private:
    CBox m_corner;
};

// Draws the top corners of a blurred window again over it, square. Hyprland blurs what was behind
// the window before it was drawn, so they get the color of the rest of the window.
class CTopCorners : public IHyprWindowDecoration {
  public:
    CTopCorners(PHLWINDOW window) : IHyprWindowDecoration(window), m_window(window) {}

    SDecorationPositioningInfo getPositioningInfo() override {
        SDecorationPositioningInfo info;
        info.policy = DECORATION_POSITION_ABSOLUTE;
        info.edges  = DECORATION_EDGE_TOP;
        return info;
    }
    void onPositioningReply(const SDecorationPositioningReply&) override {}
    eDecorationType getDecorationType() override {
        return DECORATION_CUSTOM;
    }
    eDecorationLayer getDecorationLayer() override {
        return DECORATION_LAYER_OVER;
    }
    uint64_t getDecorationFlags() override {
        return DECORATION_NON_SOLID;
    }
    std::string getDisplayName() override {
        return "TessTopCorners";
    }
    // The window's own damage covers it.
    void updateWindow(PHLWINDOW) override {}
    void damageEntire() override {}

    void draw(Render::CRenderContext& ctx, PHLMONITOR monitor, const float& a, const Render::SWindowRenderPresentation& presentation) override {
        const auto window = m_window.lock();
        if (!decorated(window) || !window->wlSurface() || !window->wlSurface()->resource() || !cornersGoOver(ctx, window, a, presentation))
            return;
        const double rounding = window->presentation().rounding();
        if (rounding <= 0)
            return;

        // As IHyprRenderer::renderWindow fills it, without the rounding.
        const auto size = window->size(Desktop::View::IGeometric::GEOMETRIC_CURRENT);
        CSurfacePassElement::SRenderData data;
        data.pMonitor = monitor;
        data.pos      = window->position(Desktop::View::IGeometric::GEOMETRIC_CURRENT) + presentation.workspaceOffset + presentation.floatingOffset;
        data.w        = std::max(size.x, 5.0);
        data.h        = std::max(size.y, 5.0);
        data.pWindow  = window;
        data.decorate = true;
        data.alpha    = window->m_ruleApplicator->opaque().valueOrDefault() ? 1.F : presentation.alpha;
        data.fadeAlpha             = presentation.fadeAlpha;
        data.blur                  = true;
        data.workspacePresentation = presentation;

        const double scale = monitor->m_scale;
        const double side  = std::min({rounding + 2 / scale, data.w / 2, data.h / 2});
        const auto   at    = data.pos - monitor->m_position;
        for (const double x : {at.x, at.x + data.w - side}) {
            const CBox corner{x, at.y, side, side};
            // Whole pixels, starting where the window's do.
            data.clipBox        = corner.copy().scale(scale).round();
            data.surfaceCounter = 0;
            window->wlSurface()->resource()->breadthfirst(
                [&](SP<CWLSurfaceResource> surface, const Vector2D& offset, void*) {
                    if (!surface->m_current.texture || surface->m_current.size.x < 1 || surface->m_current.size.y < 1)
                        return;
                    data.localPos    = offset;
                    data.texture     = surface->m_current.texture;
                    data.surface     = surface;
                    data.mainSurface = surface == window->wlSurface()->resource();
                    Render::IHyprRenderer::addPassElement(ctx, makeUnique<CCornerPass>(data, corner));
                    data.surfaceCounter++;
                },
                nullptr);
        }
    }

  private:
    PHLWINDOWREF m_window;
};

void CTitleBar::render(Render::CRenderContext& ctx, PHLMONITOR monitor, float a, bool cornersOver) {
    const auto   window = m_window.lock();
    const double scale  = monitor->m_scale;
    const auto   global = boxGlobal();

    CBox bar = {global.x - monitor->m_position.x, global.y - monitor->m_position.y, global.w, global.h};
    bar.translate(window->presentation().floatingOffset()).scale(scale).round();
    if (bar.w < 1 || bar.h < 1)
        return;

    // The fill has the window's rounded corners at the top, and its damage is clipped to the bar
    // so its bottom edge stays square (renderRect resets GL scissor per damage rect).
    const double rounding = window->presentation().rounding();
    const int    radius   = rounding > 0 ? std::max(0, (int)std::round(rounding * scale) - 2) : 0;
    const auto   power    = window->presentation().roundingPower();
    CBox         fillBox  = bar;
    fillBox.h += radius;

    static auto blurOn = CConfigValue<Config::INTEGER>("decoration:blur:enabled");
    auto        fill   = style.fill;
    // As if black lay over the bar: what is left of its light.
    const bool  dim   = window != Desktop::focusState()->window() && std::ranges::find(dimMonitors, monitor->m_name) != dimMonitors.end();
    const float light = dim ? 0.4F : 1.F;
    if (dim) {
        const float alpha = 1.F - (1.F - fill.a) * light;
        const float part  = alpha > 0 ? light * fill.a / alpha : 0;
        fill              = CHyprColor(fill.r * part, fill.g * part, fill.b * part, alpha);
    }
    fill.a *= a;
    const bool blur = style.blur && *blurOn && fill.a < 1.F;
    CRegion    barDamage = bar;
    barDamage.intersect(ctx.m_data.damage);
    if (!barDamage.empty())
        g_pHyprOpenGL->renderRect(ctx, fillBox, fill, {.damage = &barDamage, .round = radius, .roundingPower = power, .blur = blur, .blurA = a, .xray = blur && blurIsCached(ctx, window)});

    // Hyprland rounds all four corners of each of the window's surfaces. Fill the top-left and
    // top-right corner cutouts with the window's own textures so the content meets the bar with
    // square top corners while keeping rounded bottom corners. Pass topDamage explicitly because
    // renderRect and renderTexture overwrite GL scissor per damage rect.
    if (!cornersOver && radius > 0 && window->wlSurface() && window->wlSurface()->exists()) {
        if (const auto res = window->wlSurface()->resource()) {
            const auto pos       = window->position(Desktop::View::IGeometric::GEOMETRIC_CURRENT);
            const auto size      = window->size(Desktop::View::IGeometric::GEOMETRIC_CURRENT);
            CBox       winBox    = {pos.x - monitor->m_position.x, pos.y - monitor->m_position.y, size.x, size.y};
            const auto workspace = window->m_workspace;
            if (workspace && !(window->m_state & Desktop::View::WINDOW_STATE_PINNED))
                winBox.translate(workspace->m_renderOffset->value());
            winBox.translate(window->presentation().floatingOffset());

            // The surfaces from the lowest up, where Hyprland draws them. Firefox shows its content
            // in a subsurface over an empty main surface.
            struct SLayer {
                SP<CWLSurfaceResource> surface;
                CBox                   box;
            };
            std::vector<SLayer> layers;
            const auto          reported = window->backend().reportedSize();
            const bool          squeezed = window->sizeAnimation()->isBeingAnimated() && reported.x > 0 && reported.y > 0;
            res->breadthfirst(
                [&](SP<CWLSurfaceResource> surface, const Vector2D& offset, void*) {
                    const auto own = surface->m_current.size;
                    if (!surface->m_current.texture || own.x < 1 || own.y < 1)
                        return;
                    CBox box = winBox;
                    if (surface != res) {
                        const auto by = squeezed ? size / reported : Vector2D{1, 1};
                        box           = {winBox.x + offset.x, winBox.y + offset.y, own.x * by.x, own.y * by.y};
                    }
                    layers.push_back({surface, box.scale(scale).round()});
                },
                nullptr);
            winBox.scale(scale).round();

            CBox    inWindow  = {winBox.x + 1, winBox.y + 1, winBox.w - 2, winBox.h - 2};
            CBox    topStrip  = {winBox.x, winBox.y, winBox.w, std::min(winBox.h / 2.0, std::ceil(rounding * scale) + 2)};
            CRegion topDamage = topStrip;
            topDamage.intersect(ctx.m_data.damage);
            if (!topDamage.empty() && inWindow.w >= 1 && inWindow.h >= 1) {
                glClearStencil(0);
                glClear(GL_STENCIL_BUFFER_BIT);
                g_pHyprOpenGL->setCapStatus(GL_STENCIL_TEST, true);
                glStencilFunc(GL_ALWAYS, 1, -1);
                glStencilOp(GL_KEEP, GL_KEEP, GL_REPLACE);
                glColorMask(GL_FALSE, GL_FALSE, GL_FALSE, GL_FALSE);
                g_pHyprOpenGL->renderRect(ctx, inWindow, CHyprColor(0, 0, 0, 0), {.damage = &topDamage, .round = radius, .roundingPower = power});
                glColorMask(GL_TRUE, GL_TRUE, GL_TRUE, GL_TRUE);
                // Drawing leaves the stencil alone, so each surface covers the ones below it.
                glStencilFunc(GL_NOTEQUAL, 1, -1);
                glStencilOp(GL_KEEP, GL_KEEP, GL_KEEP);

                for (const auto& [surface, box] : layers)
                    g_pHyprOpenGL->renderTexture(ctx, surface->m_current.texture, box, {.damage = &topDamage, .surface = surface, .a = a});

                glClearStencil(0);
                glClear(GL_STENCIL_BUFFER_BIT);
                g_pHyprOpenGL->setCapStatus(GL_STENCIL_TEST, false);
                glStencilMask(-1);
                glStencilFunc(GL_ALWAYS, 1, 0xFF);
            }
        }
    }

    // The theme's rules along the bottom of the bar, on a transparent strip.
    if (const auto tex = texture(style.background))
        g_pHyprOpenGL->renderTexture(ctx, tex, bar, {.a = a * light});

    const auto draw = [&](SImage& image, double x, double y) {
        if (const auto tex = texture(image)) {
            CBox box = {bar.x + x * scale, bar.y + y * scale, image.size.x * scale, image.size.y * scale};
            box.round();
            g_pHyprOpenGL->renderTexture(ctx, tex, box, {.a = a * light});
        }
    };

    const auto color   = window == Desktop::focusState()->window() ? style.text : style.inactive;
    const auto logical = CBox{0, 0, global.w, global.h};
    SImage* normal[BUTTON_COUNT] = {&style.close, &style.maximize, &style.minimize};
    SImage* hover[BUTTON_COUNT]  = {&style.closeHover, &style.maximizeHover, &style.minimizeHover};
    for (int i = 0; i < BUTTON_COUNT; ++i) {
        const auto button = buttonBox(logical, i);
        const auto usable = [](SImage& image) {
            return texture(image) && image.size.x == BUTTON && image.size.y == BUTTON;
        };
        if (m_hover == i && usable(*hover[i]))
            draw(*hover[i], button.x, button.y);
        else if (usable(*normal[i]))
            draw(*normal[i], button.x, button.y);
        else if (i == MINIMIZE && !barDamage.empty()) {
            // Older themes have only close and maximize. Keep the minimize target visible.
            const double width = m_hover == i ? 12 : 10;
            CBox minus = {bar.x + (button.x + (BUTTON - width) / 2) * scale,
                          bar.y + (button.y + (BUTTON - 2) / 2) * scale, width * scale, 2 * scale};
            auto ink = color;
            ink.a *= a * light;
            minus.round();
            g_pHyprOpenGL->renderRect(ctx, minus, ink, {.damage = &barDamage});
        }
    }

    // The ornament and the title share what the buttons leave.
    const double buttons = PADDING + static_cast<int>(BUTTON_COUNT) * (BUTTON + GAP);
    double       left    = style.buttonsLeft ? buttons : PADDING;
    const double right   = style.buttonsLeft ? PADDING : buttons;
    if (texture(style.ornament) && left + style.ornament.size.x + GAP + right < global.w && style.ornament.size.y <= global.h) {
        draw(style.ornament, left, (global.h - style.ornament.size.y) / 2.0);
        left += style.ornament.size.x + GAP;
    }

    const int    width  = std::max(0.0, (global.w - left - right) * scale);
    const int    points = std::round(style.textSize * scale);
    const auto&  title  = window->metadata().title();
    if (!m_titleTexture || title != m_title || width != m_titleWidth || points != m_titlePoints || color != m_titleColor) {
        m_title        = title;
        m_titleWidth   = width;
        m_titlePoints  = points;
        m_titleColor   = color;
        m_titleTexture = title.empty() || width < 1 ? nullptr : g_pHyprRenderer->renderText(title, color, points, style.italic, style.font, width, style.weight);
    }
    if (m_titleTexture) {
        const auto size = m_titleTexture->m_size;
        double     x    = left * scale;
        if (style.center)
            x = std::clamp((bar.w - size.x) / 2.0, x, std::max(x, bar.w - right * scale - size.x));
        CBox box = {bar.x + x, bar.y + (bar.h - size.y) / 2.0, size.x, size.y};
        box.round();
        g_pHyprOpenGL->renderTexture(ctx, m_titleTexture, box, {.a = a * light});
    }
}

void addBar(PHLWINDOW window) {
    if (std::ranges::any_of(window->presentation().decorations(), [](const auto& d) { return d->getDisplayName() == "TessTitleBar"; }))
        return;
    auto bar    = makeShared<CTitleBar>(window);
    bar->m_self = bar;
    bars.emplace_back(bar);
    HyprlandAPI::addWindowDecoration(handle, window, std::move(bar));
    HyprlandAPI::addWindowDecoration(handle, window, makeShared<CTopCorners>(window));
}

// `hl.plugin.tess_titlebars.drag(window, direction)`: an X11 program asks to be moved or resized with
// the button that is down, as _NET_WM_MOVERESIZE says it. Hyprland offers that message to programs
// and then ignores it, so tess-shell passes it on. Hyprland's own handlers do the rest.
int dragX11(lua_State* lua) {
    using enum Desktop::View::eBackendResizeEdge;
    constexpr std::array EDGES = {BACKEND_RESIZE_EDGE_TOP_LEFT,     BACKEND_RESIZE_EDGE_TOP,    BACKEND_RESIZE_EDGE_TOP_RIGHT,   BACKEND_RESIZE_EDGE_RIGHT,
                                  BACKEND_RESIZE_EDGE_BOTTOM_RIGHT, BACKEND_RESIZE_EDGE_BOTTOM, BACKEND_RESIZE_EDGE_BOTTOM_LEFT, BACKEND_RESIZE_EDGE_LEFT};
    constexpr lua_Integer MOVE = EDGES.size();

    const auto id = lua_tointeger(lua, 1), direction = lua_tointeger(lua, 2);
    // The button may be up again by now, and then nothing would end the drag.
    if (!leftHeld || direction < 0 || direction > MOVE)
        return 0;
    const auto window = Desktop::focusState()->window();
    if (!validMapped(window) || !window->backend().isX11() || window->backend().clientID().id != static_cast<uint64_t>(id))
        return 0;
    auto& events = window->backend().m_events;
    if (direction == MOVE)
        events.moveRequest.emit();
    else
        events.resizeRequest.emit(EDGES[direction]);
    return 0;
}

} // namespace

// Hyprland looks for these three by name.
APICALL EXPORT std::string PLUGIN_API_VERSION() {
    return HYPRLAND_API_VERSION;
}

APICALL EXPORT PLUGIN_DESCRIPTION_INFO PLUGIN_INIT(HANDLE pluginHandle) {
    handle = pluginHandle;
    if (std::string{__hyprland_api_get_hash()} != __hyprland_api_get_client_hash()) {
        HyprlandAPI::addNotification(handle, "Title bars are off: they were built for another Hyprland version.", CHyprColor{1.0, 0.2, 0.2, 1.0}, 8000);
        throw std::runtime_error("tess-titlebars: Hyprland version mismatch");
    }

    loadStyle();
    listeners.emplace_back(Event::bus()->m_events.window.open.listen([](PHLWINDOW window) { addBar(window); }));
    listeners.emplace_back(Event::bus()->m_events.window.updateRules.listen([](PHLWINDOW window) {
        for (const auto& bar : bars) {
            if (bar && bar->owner() == window)
                bar->rulesChanged();
        }
    }));
    listeners.emplace_back(Event::bus()->m_events.input.mouse.button.listen([](IPointer::SButtonEvent e, Event::SCallbackInfo&) {
        if (e.button == LEFT)
            leftHeld = e.state == WL_POINTER_BUTTON_STATE_PRESSED;
    }));
    HyprlandAPI::addLuaFunction(handle, "tess_titlebars", "drag", dragX11);
    // tess-ui writes the style and then reloads Hyprland.
    listeners.emplace_back(Event::bus()->m_events.config.reloaded.listen([] {
        loadStyle();
        for (const auto& bar : bars) {
            if (bar)
                bar->reload();
        }
    }));
    for (const auto& window : Desktop::windowState()->windows()) {
        if (!window->isHidden() && validMapped(window))
            addBar(window);
    }

    return {"tess-titlebars", "Title bars for floating windows.", "TessOS", "0.1.14"};
}

APICALL EXPORT void PLUGIN_EXIT() {
    listeners.clear();
    g_pHyprRenderer->context().m_pass.removeAllOfType("CTitleBarPass");
    g_pHyprRenderer->context().m_pass.removeAllOfType("CTessCornerPass");
    for (const auto& monitor : State::monitorState()->monitors())
        monitor->m_scheduledRecalc = true;
    style = {};
}
