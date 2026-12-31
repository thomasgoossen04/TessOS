//! What a frame is made of: pictures, shapes and frosted glass, as Smithay draws them.

use std::hash::{DefaultHasher, Hash, Hasher};
use std::rc::Rc;

use smithay::backend::renderer::element::surface::{
    WaylandSurfaceRenderElement, WaylandSurfaceTexture,
};
use smithay::backend::renderer::element::{Element, Id, Kind, RenderElement, UnderlyingStorage};
use smithay::backend::renderer::gles::{
    GlesError, GlesFrame, GlesPixelProgram, GlesRenderer, GlesTexProgram, GlesTexture, Uniform,
    UniformName, UniformType, ffi,
};
use smithay::backend::renderer::utils::{CommitCounter, DamageSet, OpaqueRegions};
use smithay::backend::renderer::{Frame, Texture};
use smithay::utils::{Buffer, Physical, Point, Rectangle, Scale, Size, Transform};

use crate::blur::{Programs, Settings, SharedFrost};
use crate::cursor::Arrow;

type Area = Rectangle<i32, Physical>;

/// The programs that draw parts.
#[derive(Debug)]
pub(crate) struct Shaders {
    rounded: GlesTexProgram,
    frost: GlesTexProgram,
    shape: GlesPixelProgram,
    pub(crate) blur: Option<Programs>,
}

impl Shaders {
    pub(crate) fn new(renderer: &mut GlesRenderer) -> Result<Shaders, GlesError> {
        let name = |name: &'static str, kind| UniformName::new(name, kind);
        let (one, two, four) = (UniformType::_1f, UniformType::_2f, UniformType::_4f);
        Ok(Shaders {
            rounded: renderer.compile_custom_texture_shader(
                include_str!("shaders/rounded.frag"),
                &[name("clip", four), name("radius", one)],
            )?,
            frost: renderer.compile_custom_texture_shader(
                include_str!("shaders/frost.frag"),
                &[
                    name("behind", UniformType::_1i),
                    name("area", four),
                    name("spread", one),
                    name("noise", one),
                    name("brightness", one),
                    name("threshold", one),
                    name("clip", four),
                    name("radius", one),
                ],
            )?,
            shape: renderer.compile_custom_pixel_shader(
                include_str!("shaders/shape.frag"),
                &[
                    name("clip", four),
                    name("radius", one),
                    name("ring", one),
                    name("shadow", one),
                    name("glow", one),
                    name("power", one),
                    name("cast", four),
                    name("from", four),
                    name("to", four),
                    name("toward", two),
                ],
            )?,
            blur: Programs::new(renderer),
        })
    }
}

/// A rounded rectangle that a part stays inside of.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct Clip {
    pub(crate) rect: Area,
    pub(crate) radius: f32,
}

#[derive(Debug, Clone)]
pub(crate) enum What {
    Surface(Rc<WaylandSurfaceRenderElement<GlesRenderer>>),
    Image(GlesTexture),
    Arrow(crate::cursor::Arrow),
    /// Premultiplied, like all colors here.
    Fill([f32; 4]),
    /// Around the clip.
    Ring {
        width: f32,
        from: [f32; 4],
        to: [f32; 4],
        toward: (f32, f32),
    },
    Shadow {
        reach: f32,
        /// 0 for an edge that doesn't fade.
        power: f32,
        color: [f32; 4],
        /// What casts it, which the clip cuts out of it.
        cast: Area,
    },
    /// Inside the clip, fading inward from its edge.
    Glow {
        reach: f32,
        power: f32,
        from: [f32; 4],
        to: [f32; 4],
        toward: (f32, f32),
    },
    Frost(Frosted),
    /// The shader of the owner over everything.
    Filter(crate::filter::Filtered),
}

#[derive(Debug, Clone)]
pub(crate) struct Frosted {
    pub(crate) settings: Settings,
    pub(crate) cache: SharedFrost,
    /// What the glass covers.
    pub(crate) shape: Area,
    /// What the blurred picture shows: the whole output for the picture of the wallpaper that all
    /// glass shares, or `None` for what is behind this one. The part itself is then larger than
    /// the glass, by what shines in from the sides.
    pub(crate) shared: Option<Area>,
    /// Only where this picture is less transparent.
    pub(crate) mask: Option<(Rc<WaylandSurfaceRenderElement<GlesRenderer>>, f32)>,
    /// Stands for everything behind.
    pub(crate) of: u64,
}

#[derive(Debug, Clone)]
pub(crate) struct Part {
    pub(crate) id: Id,
    pub(crate) commit: CommitCounter,
    pub(crate) rect: Area,
    pub(crate) alpha: f32,
    pub(crate) clip: Option<Clip>,
    pub(crate) what: What,
    pub(crate) kind: Kind,
    /// Nothing of it shows outside of this.
    pub(crate) crop: Option<Area>,
    /// Whether what is behind has to be drawn although this hides it, for glass in front.
    pub(crate) show_through: bool,
    pub(crate) shaders: Rc<Shaders>,
}

impl Part {
    /// Everything that decides how it looks, but for the pictures themselves.
    pub(crate) fn sign(&self, hasher: &mut DefaultHasher) {
        self.id.hash(hasher);
        self.current_commit().distance(None).hash(hasher);
        let start = CommitCounter::from(0);
        self.current_commit().distance(Some(start)).hash(hasher);
        for n in [
            self.rect.loc.x,
            self.rect.loc.y,
            self.rect.size.w,
            self.rect.size.h,
        ] {
            n.hash(hasher);
        }
        self.alpha.to_bits().hash(hasher);
    }

    /// Makes it larger or smaller around a point.
    pub(crate) fn zoom(&mut self, around: Point<f64, Physical>, by: f64) {
        if by == 1. {
            return;
        }
        let zoom = |rect: Area| {
            let place = |v: i32, c: f64| (c + (f64::from(v) - c) * by).round() as i32;
            let (x, y) = (place(rect.loc.x, around.x), place(rect.loc.y, around.y));
            let right = place(rect.loc.x + rect.size.w, around.x);
            let bottom = place(rect.loc.y + rect.size.h, around.y);
            Area::new((x, y).into(), (right - x, bottom - y).into())
        };
        self.rect = zoom(self.rect);
        if let Some(clip) = &mut self.clip {
            clip.rect = zoom(clip.rect);
            clip.radius *= by as f32;
        }
        self.crop = self.crop.map(zoom);
        if let What::Ring { width, .. } = &mut self.what {
            *width *= by as f32;
        }
        if let What::Glow { reach, .. } = &mut self.what {
            *reach *= by as f32;
        }
        if let What::Shadow { reach, cast, .. } = &mut self.what {
            *reach *= by as f32;
            *cast = zoom(*cast);
        }
        if let What::Frost(frost) = &mut self.what {
            frost.shape = zoom(frost.shape);
        }
    }

    pub(crate) fn shift(&mut self, x: i32, y: i32) {
        let by = Point::from((x, y));
        self.rect.loc += by;
        if let Some(clip) = &mut self.clip {
            clip.rect.loc += by;
        }
        if let Some(crop) = &mut self.crop {
            crop.loc += by;
        }
        if let What::Frost(frost) = &mut self.what {
            frost.shape.loc += by;
        }
        if let What::Shadow { cast, .. } = &mut self.what {
            cast.loc += by;
        }
    }

    fn is_natural(&self, surface: &WaylandSurfaceRenderElement<GlesRenderer>) -> bool {
        surface.geometry(Scale::from(1.)).size == self.rect.size || self.scaled(surface).is_some()
    }

    /// The scale at which the surface has this size, one of those outputs have.
    fn scaled(&self, surface: &WaylandSurfaceRenderElement<GlesRenderer>) -> Option<Scale<f64>> {
        let size = surface.view().dst;
        if size.w == 0 || size.h == 0 {
            return None;
        }
        let scale = f64::from(self.rect.size.w) / f64::from(size.w);
        Some(Scale::from((
            scale,
            f64::from(self.rect.size.h) / f64::from(size.h),
        )))
    }

    /// The clip if it cuts anything off.
    fn cut(&self) -> Option<Clip> {
        self.clip
            .filter(|clip| clip.radius > 0. || !clip.rect.contains_rect(self.rect))
    }
}

/// Works out for each piece of glass whether what is behind it changed. `parts` go from the front
/// to the back.
pub(crate) fn settle_frost(parts: &mut [Part]) {
    for at in 0..parts.len() {
        let What::Frost(frost) = &mut parts[at].what else {
            continue;
        };
        if frost.shared.is_some() {
            // Its picture was made before the frame.
            frost.of = frost.cache.borrow().of.unwrap_or(0);
            let of = frost.of;
            parts[at].commit = CommitCounter::from(of as usize);
            continue;
        }
        let (front, behind) = parts.split_at_mut(at + 1);
        let glass = &mut front[at];
        let rect = glass.rect;
        let mut hasher = DefaultHasher::new();
        for part in behind.iter().filter(|part| part.rect.overlaps(rect)) {
            part.sign(&mut hasher);
        }
        for n in [rect.loc.x, rect.loc.y, rect.size.w, rect.size.h] {
            n.hash(&mut hasher);
        }
        let What::Frost(frost) = &mut glass.what else {
            continue;
        };
        frost.settings.size.to_bits().hash(&mut hasher);
        frost.settings.contrast.to_bits().hash(&mut hasher);
        frost.settings.vibrancy.to_bits().hash(&mut hasher);
        let of = hasher.finish();
        frost.of = of;
        // A new number for each new picture, so that all of the glass is drawn again.
        glass.commit = CommitCounter::from(of as usize);
        if frost.cache.borrow().of != Some(of) {
            for part in front[..at]
                .iter_mut()
                .filter(|part| part.rect.overlaps(rect))
            {
                part.show_through = true;
            }
        }
    }
}

/// Where a rectangle of the output is in the picture that is drawn, as OpenGL counts.
struct Onto {
    m: [f32; 9],
    size: (f32, f32),
}

impl Onto {
    fn new(frame: &GlesFrame<'_, '_>) -> Onto {
        let m = *frame.projection();
        // Each axis of the picture takes one axis of the output, the other one when it is turned.
        let size = (
            2. / (m[0].abs() + m[3].abs()),
            2. / (m[1].abs() + m[4].abs()),
        );
        Onto { m, size }
    }

    /// The left, the bottom, the width and the height.
    fn rect(&self, rect: Area) -> (f32, f32, f32, f32) {
        let point = |x: i32, y: i32| {
            let (x, y) = (x as f32, y as f32);
            let along = |at: usize| self.m[at] * x + self.m[at + 3] * y + self.m[at + 6];
            (
                (along(0) + 1.) / 2. * self.size.0,
                (along(1) + 1.) / 2. * self.size.1,
            )
        };
        let a = point(rect.loc.x, rect.loc.y);
        let b = point(rect.loc.x + rect.size.w, rect.loc.y + rect.size.h);
        let (x, y) = (a.0.min(b.0), a.1.min(b.1));
        (x, y, (a.0 - b.0).abs(), (a.1 - b.1).abs())
    }

    fn middle(&self, rect: Area) -> [f32; 4] {
        let (x, y, w, h) = self.rect(rect);
        [x + w / 2., y + h / 2., w / 2., h / 2.]
    }
}

impl Element for Part {
    fn id(&self) -> &Id {
        &self.id
    }

    fn current_commit(&self) -> CommitCounter {
        match &self.what {
            What::Surface(surface) => surface.current_commit(),
            _ => self.commit,
        }
    }

    fn src(&self) -> Rectangle<f64, Buffer> {
        match &self.what {
            What::Surface(surface) => surface.src(),
            What::Image(texture) | What::Arrow(Arrow { texture, .. }) => {
                Rectangle::from_size(texture.size().to_f64())
            }
            _ => Rectangle::from_size((1., 1.).into()),
        }
    }

    fn transform(&self) -> Transform {
        match &self.what {
            What::Surface(surface) => surface.transform(),
            _ => Transform::Normal,
        }
    }

    fn geometry(&self, _: Scale<f64>) -> Area {
        self.rect
    }

    fn damage_since(
        &self,
        _: Scale<f64>,
        commit: Option<CommitCounter>,
    ) -> DamageSet<i32, Physical> {
        if let What::Surface(surface) = &self.what
            && let Some(scale) = self.scaled(surface)
        {
            return surface.damage_since(scale, commit);
        }
        if commit == Some(self.current_commit()) {
            DamageSet::default()
        } else {
            DamageSet::from_slice(&[Rectangle::from_size(self.rect.size)])
        }
    }

    fn opaque_regions(&self, _: Scale<f64>) -> OpaqueRegions<i32, Physical> {
        if self.alpha < 1. || self.show_through {
            return OpaqueRegions::default();
        }
        let mut regions: Vec<Area> = match &self.what {
            What::Surface(surface) => match self.scaled(surface) {
                Some(scale) if surface.alpha() >= 1. => {
                    surface.opaque_regions(scale).iter().copied().collect()
                }
                _ => Vec::new(),
            },
            What::Fill(color) if color[3] >= 1. => vec![Rectangle::from_size(self.rect.size)],
            _ => Vec::new(),
        };
        if let Some(mut crop) = self.crop {
            crop.loc -= self.rect.loc;
            regions = regions
                .into_iter()
                .filter_map(|region| region.intersection(crop))
                .collect();
        }
        if let Some(clip) = self.cut() {
            let mut rect = clip.rect;
            rect.loc -= self.rect.loc;
            regions = regions
                .into_iter()
                .filter_map(|region| region.intersection(rect))
                .collect();
            let r = clip.radius.ceil() as i32;
            if r > 0 {
                let (right, bottom) = (rect.loc.x + rect.size.w - r, rect.loc.y + rect.size.h - r);
                let corners = [
                    (rect.loc.x, rect.loc.y),
                    (right, rect.loc.y),
                    (rect.loc.x, bottom),
                    (right, bottom),
                ]
                .map(|at| Area::new(at.into(), (r, r).into()));
                regions = Rectangle::subtract_rects_many(regions, corners);
            }
        }
        OpaqueRegions::from_slice(&regions)
    }

    fn alpha(&self) -> f32 {
        self.alpha
    }

    fn kind(&self) -> Kind {
        self.kind
    }
}

impl RenderElement<GlesRenderer> for Part {
    fn draw(
        &self,
        frame: &mut GlesFrame<'_, '_>,
        src: Rectangle<f64, Buffer>,
        dst: Area,
        damage: &[Area],
        opaque: &[Area],
    ) -> Result<(), GlesError> {
        let cropped: Vec<Area>;
        let damage = match self.crop {
            Some(mut crop) if !crop.contains_rect(dst) => {
                crop.loc -= dst.loc;
                cropped = damage.iter().filter_map(|d| d.intersection(crop)).collect();
                &cropped[..]
            }
            _ => damage,
        };
        if damage.is_empty() {
            return Ok(());
        }
        let shape = |frame: &mut GlesFrame<'_, '_>, clip: Clip, look: Shape| {
            let onto = Onto::new(frame);
            frame.render_pixel_shader_to(
                &self.shaders.shape,
                Rectangle::from_size((1., 1.).into()),
                dst,
                Size::from((1, 1)),
                Some(damage),
                self.alpha,
                &[
                    Uniform::new("clip", onto.middle(clip.rect)),
                    Uniform::new("radius", clip.radius),
                    Uniform::new("ring", look.ring),
                    Uniform::new("shadow", look.shadow),
                    Uniform::new("glow", look.glow),
                    Uniform::new("power", look.power),
                    Uniform::new("cast", onto.middle(look.cast.unwrap_or(clip.rect))),
                    Uniform::new("from", look.from),
                    Uniform::new("to", look.to),
                    Uniform::new("toward", look.toward),
                ],
            )
        };
        let whole = Clip {
            rect: dst,
            radius: 0.,
        };
        match &self.what {
            What::Surface(_) | What::Image(_) | What::Arrow(_) => {
                let cut = self.cut();
                if let Some(clip) = cut {
                    let onto = Onto::new(frame);
                    let uniforms = vec![
                        Uniform::new("clip", onto.middle(clip.rect)).into_owned(),
                        Uniform::new("radius", clip.radius).into_owned(),
                    ];
                    frame.override_default_tex_program(self.shaders.rounded.clone(), uniforms);
                }
                let done = match &self.what {
                    What::Surface(surface) => match surface.texture() {
                        WaylandSurfaceTexture::Texture(texture) => Frame::render_texture_from_to(
                            frame,
                            texture,
                            src,
                            dst,
                            damage,
                            opaque,
                            surface.transform(),
                            self.alpha,
                        ),
                        WaylandSurfaceTexture::SolidColor(color) => {
                            let color = [color.r(), color.g(), color.b(), color.a()];
                            let look = Shape {
                                from: color,
                                to: color,
                                ..Shape::default()
                            };
                            shape(frame, cut.unwrap_or(whole), look)
                        }
                    },
                    What::Image(texture) | What::Arrow(Arrow { texture, .. }) => {
                        Frame::render_texture_from_to(
                            frame,
                            texture,
                            src,
                            dst,
                            damage,
                            opaque,
                            Transform::Normal,
                            self.alpha,
                        )
                    }
                    _ => Ok(()),
                };
                if cut.is_some() {
                    frame.clear_tex_program_override();
                }
                done
            }
            What::Fill(color) => match self.cut() {
                None => {
                    let [r, g, b, a] = color.map(|c| c * self.alpha);
                    Frame::draw_solid(frame, dst, damage, [r, g, b, a].into())
                }
                Some(clip) => {
                    let look = Shape {
                        from: *color,
                        to: *color,
                        ..Shape::default()
                    };
                    shape(frame, clip, look)
                }
            },
            What::Ring {
                width,
                from,
                to,
                toward,
            } => {
                if *width <= 0. {
                    return Ok(());
                }
                let look = Shape {
                    ring: *width,
                    from: *from,
                    to: *to,
                    toward: [toward.0, toward.1],
                    ..Shape::default()
                };
                shape(frame, self.clip.unwrap_or(whole), look)
            }
            What::Shadow {
                reach,
                power,
                color,
                cast,
            } => {
                let look = Shape {
                    shadow: *reach,
                    power: *power,
                    cast: Some(*cast),
                    from: *color,
                    to: *color,
                    ..Shape::default()
                };
                shape(frame, self.clip.unwrap_or(whole), look)
            }
            What::Glow {
                reach,
                power,
                from,
                to,
                toward,
            } => {
                let look = Shape {
                    glow: *reach,
                    power: *power,
                    from: *from,
                    to: *to,
                    toward: [toward.0, toward.1],
                    ..Shape::default()
                };
                shape(frame, self.clip.unwrap_or(whole), look)
            }
            What::Frost(frost) => self.draw_frost(frame, frost, damage),
            What::Filter(filter) => frame.with_context(|gl| filter.paint(gl)),
        }
    }

    fn underlying_storage(&self, renderer: &mut GlesRenderer) -> Option<UnderlyingStorage<'_>> {
        match &self.what {
            What::Surface(surface)
                if self.cut().is_none()
                    && self.crop.is_none_or(|crop| crop.contains_rect(self.rect))
                    && self.alpha >= 1.
                    && !self.show_through
                    && self.is_natural(surface) =>
            {
                surface.underlying_storage(renderer)
            }
            What::Arrow(arrow) => Some(UnderlyingStorage::Memory(&arrow.pixels)),
            _ => None,
        }
    }
}

#[derive(Default)]
struct Shape {
    ring: f32,
    shadow: f32,
    glow: f32,
    power: f32,
    cast: Option<Area>,
    from: [f32; 4],
    to: [f32; 4],
    toward: [f32; 2],
}

impl Part {
    fn draw_frost(
        &self,
        frame: &mut GlesFrame<'_, '_>,
        frost: &Frosted,
        damage: &[Area],
    ) -> Result<(), GlesError> {
        let Some(programs) = &self.shaders.blur else {
            return Ok(());
        };
        let onto = Onto::new(frame);
        let (x, y, w, h) = onto.rect(frost.shared.unwrap_or(self.rect));
        let mut cache = frost.cache.borrow_mut();
        if cache.of != Some(frost.of) && frost.shared.is_none() {
            let from = (
                x.round() as i32,
                y.round() as i32,
                w.round() as i32,
                h.round() as i32,
            );
            let whole = (onto.size.0.round() as i32, onto.size.1.round() as i32);
            frame.with_context(|gl| cache.make(gl, programs, frost.settings, from, whole))?;
            cache.of = Some(frost.of);
        }
        let Some(blurred) = cache.texture() else {
            return Ok(());
        };
        let (texture, src, transform, dst, threshold) = match &frost.mask {
            Some((surface, threshold)) => match surface.texture() {
                WaylandSurfaceTexture::Texture(texture) => {
                    let (src, transform) = (surface.src(), surface.transform());
                    (texture, src, transform, frost.shape, *threshold)
                }
                WaylandSurfaceTexture::SolidColor(color) if color.a() <= *threshold => {
                    return Ok(());
                }
                WaylandSurfaceTexture::SolidColor(_) => {
                    let src = Rectangle::from_size(blurred.size().to_f64());
                    (blurred, src, Transform::Normal, frost.shape, -1.)
                }
            },
            None => {
                let src = Rectangle::from_size(blurred.size().to_f64());
                (blurred, src, Transform::Normal, frost.shape, -1.)
            }
        };
        let offset = self.rect.loc - dst.loc;
        let inside = Rectangle::from_size(dst.size);
        let damage: Vec<Area> = damage
            .iter()
            .filter_map(|rect| {
                let mut rect = *rect;
                rect.loc += offset;
                rect.intersection(inside)
            })
            .collect();
        if damage.is_empty() {
            return Ok(());
        }
        let clip = self.clip.unwrap_or(Clip {
            rect: dst,
            radius: 0.,
        });
        let id = blurred.tex_id();
        frame.with_context(|gl| {
            // SAFETY: the context is current and the texture is there until after the draw.
            unsafe {
                gl.ActiveTexture(ffi::TEXTURE1);
                gl.BindTexture(ffi::TEXTURE_2D, id);
                gl.ActiveTexture(ffi::TEXTURE0);
            }
        })?;
        frame.render_texture_from_to(
            texture,
            src,
            dst,
            &damage,
            &[],
            transform,
            self.alpha,
            Some(&self.shaders.frost),
            &[
                Uniform::new("behind", 1),
                Uniform::new("area", [x, y, 1. / w.max(1.), 1. / h.max(1.)]),
                Uniform::new("spread", frost.settings.size.max(1.)),
                Uniform::new("noise", frost.settings.noise),
                Uniform::new("brightness", frost.settings.brightness),
                Uniform::new("threshold", threshold),
                Uniform::new("clip", onto.middle(clip.rect)),
                Uniform::new("radius", clip.radius),
            ],
        )
    }
}
