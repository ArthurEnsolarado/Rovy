//! Direct2D + DirectWrite. O mesmo desenho vai para uma janela (DirectComposition)
//! ou para um PNG, então dá para ver a interface sem abrir nada na tela.

use crate::theme::{Col, Look};
use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::hash::{Hash, Hasher};
use std::sync::Arc;
use std::sync::atomic::{AtomicU32, Ordering::Relaxed};
use std::sync::atomic::{AtomicU64, Ordering};
use windows::Win32::Foundation::*;
use windows::Win32::Graphics::Direct2D::Common::*;
use windows::Win32::Graphics::Direct2D::*;
use windows::Win32::Graphics::Direct3D::*;
use windows::Win32::Graphics::Direct3D11::*;
use windows::Win32::Graphics::DirectComposition::*;
use windows::Win32::Graphics::DirectWrite::*;
use windows::Win32::Graphics::Dxgi::Common::*;
use windows::Win32::Graphics::Dxgi::*;
use windows::Win32::Graphics::Imaging::*;
use windows::Win32::System::Com::*;
use windows::core::*;
use windows_numerics::{Matrix3x2, Vector2};

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct R {
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
}

pub fn r(x: f32, y: f32, w: f32, h: f32) -> R {
    R { x, y, w, h }
}

impl R {
    pub fn right(&self) -> f32 {
        self.x + self.w
    }
    pub fn bottom(&self) -> f32 {
        self.y + self.h
    }
    pub fn inset(&self, d: f32) -> R {
        r(self.x + d, self.y + d, self.w - 2.0 * d, self.h - 2.0 * d)
    }
    pub fn has(&self, p: (f32, f32)) -> bool {
        p.0 >= self.x && p.0 < self.right() && p.1 >= self.y && p.1 < self.bottom()
    }
    fn d2d(&self) -> D2D_RECT_F {
        D2D_RECT_F { left: self.x, top: self.y, right: self.right(), bottom: self.bottom() }
    }
}

/// Imagem BGRA pré-multiplicada, que pode viajar entre threads.
pub struct Img {
    pub id: u64,
    pub w: u32,
    pub h: u32,
    pub px: Vec<u8>,
}

impl Img {
    pub fn new(w: u32, h: u32, px: Vec<u8>) -> Arc<Img> {
        static NEXT: AtomicU64 = AtomicU64::new(1);
        Arc::new(Img { id: NEXT.fetch_add(1, Ordering::Relaxed), w, h, px })
    }
}

pub enum Src<'a> {
    Path(&'a str),
    Bytes(&'a [u8]),
}

/// Maior imagem aceita, em pixels. Um arquivo pequeno pode declarar um tamanho absurdo.
const MAX_PIXELS: u64 = 150_000_000;

/// Decodifica qualquer formato que o Windows conheça, com o lado maior até `max`.
pub fn decode(src: Src, max: u32) -> Result<Arc<Img>> {
    decode_by(src, |w, h| max as f32 / w.max(h))
}

/// Decodifica no menor tamanho que ainda cobre `cw` x `ch`.
pub fn decode_cover(src: Src, cw: u32, ch: u32) -> Result<Arc<Img>> {
    decode_by(src, |w, h| (cw as f32 / w).max(ch as f32 / h))
}

fn decode_by(src: Src, scale: impl Fn(f32, f32) -> f32) -> Result<Arc<Img>> {
    unsafe {
        let wic: IWICImagingFactory = CoCreateInstance(&CLSID_WICImagingFactory, None, CLSCTX_INPROC_SERVER)?;
        let dec = match src {
            Src::Path(p) => {
                wic.CreateDecoderFromFilename(&HSTRING::from(p), None, GENERIC_READ, WICDecodeMetadataCacheOnDemand)?
            }
            Src::Bytes(b) => {
                let s = wic.CreateStream()?;
                s.InitializeFromMemory(b)?;
                wic.CreateDecoderFromStream(&s, std::ptr::null(), WICDecodeMetadataCacheOnLoad)?
            }
        };
        let frame = dec.GetFrame(0)?;
        let (mut w, mut h) = (0, 0);
        frame.GetSize(&mut w, &mut h)?;
        if w == 0 || h == 0 || w as u64 * h as u64 > MAX_PIXELS {
            return Err(E_INVALIDARG.into());
        }
        let k = scale(w as f32, h as f32).min(1.0);
        let (w, h) = (((w as f32 * k).ceil() as u32).max(1), ((h as f32 * k).ceil() as u32).max(1));
        if w as u64 * h as u64 > 40_000_000 {
            return Err(E_INVALIDARG.into());
        }
        let scaler = wic.CreateBitmapScaler()?;
        scaler.Initialize(&frame, w, h, WICBitmapInterpolationModeFant)?;
        let conv = wic.CreateFormatConverter()?;
        conv.Initialize(
            &scaler,
            &GUID_WICPixelFormat32bppPBGRA,
            WICBitmapDitherTypeNone,
            None,
            0.0,
            WICBitmapPaletteTypeCustom,
        )?;
        let mut px = vec![0u8; (w * h * 4) as usize];
        conv.CopyPixels(std::ptr::null(), w * 4, &mut px)?;
        Ok(Img::new(w, h, px))
    }
}

pub fn save_png(path: &str, w: u32, h: u32, px: &[u8]) -> Result<()> {
    unsafe {
        let wic: IWICImagingFactory = CoCreateInstance(&CLSID_WICImagingFactory, None, CLSCTX_INPROC_SERVER)?;
        let s = wic.CreateStream()?;
        s.InitializeFromFilename(&HSTRING::from(path), GENERIC_WRITE.0)?;
        let enc = wic.CreateEncoder(&GUID_ContainerFormatPng, std::ptr::null())?;
        enc.Initialize(&s, WICBitmapEncoderNoCache)?;
        let mut frame = None;
        enc.CreateNewFrame(&mut frame, std::ptr::null_mut())?;
        let frame = frame.ok_or(E_FAIL)?;
        frame.Initialize(None)?;
        frame.SetSize(w, h)?;
        let mut fmt = GUID_WICPixelFormat32bppBGRA;
        frame.SetPixelFormat(&mut fmt)?;
        frame.WritePixels(h, w * 4, px)?;
        frame.Commit()?;
        enc.Commit()
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Hash)]
pub enum Fam {
    /// Bahnschrift: números e rótulos de instrumento.
    Dial,
    /// Segoe UI Variable: texto de leitura.
    Text,
    Icon,
}

#[derive(Clone, Copy, PartialEq)]
pub struct Sty {
    pub f: Fam,
    pub s: f32,
    pub w: i32,
}

pub const fn dial(s: f32) -> Sty {
    Sty { f: Fam::Dial, s, w: 400 }
}
pub const fn txt(s: f32) -> Sty {
    Sty { f: Fam::Text, s, w: 400 }
}
impl Sty {
    pub const fn bold(self) -> Sty {
        Sty { w: 600, ..self }
    }
}

#[derive(Clone, Copy, PartialEq)]
pub enum Al {
    L,
    C,
    R,
}

pub struct Gfx {
    /// Desenhando pelo processador porque a placa não respondeu.
    pub soft: bool,
    dxgi: IDXGIDevice,
    dcomp: IDCompositionDevice,
    dc: ID2D1DeviceContext,
    /// Onde os carimbos são desenhados, sem interromper o quadro em andamento.
    side: ID2D1DeviceContext,
    aside: Cell<bool>,
    /// Desenhos prontos, para colar em vez de refazer a cada quadro.
    stamps: RefCell<HashMap<u64, ID2D1Bitmap1>>,
    /// Degradês já na placa: criar um custa mais que desenhar com ele.
    grads: RefCell<HashMap<u64, ID2D1GradientStopCollection>>,
    dw: IDWriteFactory,
    brush: ID2D1SolidColorBrush,
    fmts: RefCell<HashMap<(Look, Fam, u32, i32), IDWriteTextFormat>>,
    look: Cell<Look>,
    /// Imagens já na placa e quando cada uma foi usada.
    /// Reduzidas ficam uma vez por largura: 0 é a original.
    bmps: RefCell<HashMap<(u64, u32), (ID2D1Bitmap1, u32)>>,
    scale: Cell<f32>,
    uses: Cell<u32>,
    /// Textos já montados. Montar é o mais caro de um quadro, e quase todos se repetem no seguinte.
    texts: RefCell<HashMap<u64, (IDWriteTextLayout, u32)>>,
    texts_used: Cell<u32>,
    alpha: Cell<f32>,
}

/// Uma janela com transparência por pixel.
pub struct Target {
    sc: IDXGISwapChain1,
    _t: IDCompositionTarget,
    v: IDCompositionVisual,
    fx: IDCompositionEffectGroup,
    size: (u32, u32),
}

/// Quantas vezes a placa ainda vai faltar. Só os testes mexem.
pub static BROKEN: AtomicU32 = AtomicU32::new(0);

impl Gfx {
    pub fn new() -> Result<Gfx> {
        unsafe {
            if BROKEN.try_update(Relaxed, Relaxed, |n| n.checked_sub(1)).is_ok() {
                return Err(E_FAIL.into());
            }
            let mut dev: Option<ID3D11Device> = None;
            // ROVY_PLACA=programa desenha sem placa nenhuma: é como testamos o que não depende da marca
            let forced = std::env::var("ROVY_PLACA").is_ok_and(|v| v == "programa");
            let mut soft = forced;
            for kind in [D3D_DRIVER_TYPE_HARDWARE, D3D_DRIVER_TYPE_WARP].into_iter().skip(forced as usize) {
                soft = kind == D3D_DRIVER_TYPE_WARP;
                let ok = D3D11CreateDevice(
                    None,
                    kind,
                    HMODULE::default(),
                    D3D11_CREATE_DEVICE_BGRA_SUPPORT,
                    None,
                    D3D11_SDK_VERSION,
                    Some(&mut dev),
                    None,
                    None,
                );
                if ok.is_ok() {
                    break;
                }
            }
            let dxgi: IDXGIDevice = dev.ok_or(E_FAIL)?.cast()?;
            let d2d = D2D1CreateDevice(&dxgi, None)?;
            let dc = d2d.CreateDeviceContext(D2D1_DEVICE_CONTEXT_OPTIONS_NONE)?;
            let side = d2d.CreateDeviceContext(D2D1_DEVICE_CONTEXT_OPTIONS_NONE)?;
            dc.SetTextAntialiasMode(D2D1_TEXT_ANTIALIAS_MODE_GRAYSCALE);
            side.SetTextAntialiasMode(D2D1_TEXT_ANTIALIAS_MODE_GRAYSCALE);
            let brush = dc.CreateSolidColorBrush(&D2D1_COLOR_F::default(), None)?;
            Ok(Gfx {
                soft: soft && !forced,
                dcomp: DCompositionCreateDevice(&dxgi)?,
                dxgi,
                dc,
                side,
                aside: Cell::new(false),
                stamps: RefCell::default(),
                grads: RefCell::default(),
                dw: DWriteCreateFactory(DWRITE_FACTORY_TYPE_SHARED)?,
                brush,
                fmts: RefCell::default(),
                look: Cell::default(),
                bmps: RefCell::default(),
                scale: Cell::new(1.0),
                uses: Cell::new(0),
                texts: RefCell::default(),
                texts_used: Cell::new(0),
                alpha: Cell::new(1.0),
            })
        }
    }

    pub fn target(&self, hwnd: HWND, w: u32, h: u32) -> Result<Target> {
        unsafe {
            let f: IDXGIFactory2 = self.dxgi.GetAdapter()?.GetParent()?;
            let desc = DXGI_SWAP_CHAIN_DESC1 {
                Width: w.max(1),
                Height: h.max(1),
                Format: DXGI_FORMAT_B8G8R8A8_UNORM,
                SampleDesc: DXGI_SAMPLE_DESC { Count: 1, Quality: 0 },
                BufferUsage: DXGI_USAGE_RENDER_TARGET_OUTPUT,
                BufferCount: 2,
                SwapEffect: DXGI_SWAP_EFFECT_FLIP_SEQUENTIAL,
                AlphaMode: DXGI_ALPHA_MODE_PREMULTIPLIED,
                ..Default::default()
            };
            let sc = f.CreateSwapChainForComposition(&self.dxgi, &desc, None)?;
            let t = self.dcomp.CreateTargetForHwnd(hwnd, true)?;
            let v = self.dcomp.CreateVisual()?;
            v.SetContent(&sc)?;
            t.SetRoot(&v)?;
            self.dcomp.Commit()?;
            let fx = self.dcomp.CreateEffectGroup()?;
            Ok(Target { sc, _t: t, v, fx, size: (w, h) })
        }
    }

    /// Opacidade e deslocamento vertical (em pixels) da janela já desenhada. Quem mexe é o
    /// compositor do Windows, então animar assim não custa redesenho nenhum.
    pub fn pose(&self, t: &Target, opacity: f32, dy: f32) {
        unsafe {
            let _ = t.fx.SetOpacity2(opacity.clamp(0.0, 1.0));
            let _ = if opacity < 1.0 { t.v.SetEffect(&t.fx) } else { t.v.SetEffect(None::<&IDCompositionEffect>) };
            let _ = t.v.SetOffsetY2(dy);
            let _ = self.dcomp.Commit();
        }
    }

    fn dc(&self) -> &ID2D1DeviceContext {
        if self.aside.get() { &self.side } else { &self.dc }
    }

    fn props(opts: D2D1_BITMAP_OPTIONS) -> D2D1_BITMAP_PROPERTIES1 {
        D2D1_BITMAP_PROPERTIES1 {
            pixelFormat: D2D1_PIXEL_FORMAT {
                format: DXGI_FORMAT_B8G8R8A8_UNORM,
                alphaMode: D2D1_ALPHA_MODE_PREMULTIPLIED,
            },
            dpiX: 96.0,
            dpiY: 96.0,
            bitmapOptions: opts,
            ..Default::default()
        }
    }

    fn draw(&self, scale: f32, f: impl FnOnce()) -> Result<()> {
        unsafe {
            self.dc().BeginDraw();
            self.scale.set(scale);
            self.dc().SetTransform(&Matrix3x2 { M11: scale, M12: 0.0, M21: 0.0, M22: scale, M31: 0.0, M32: 0.0 });
            self.dc().Clear(Some(&D2D1_COLOR_F::default()));
            self.alpha.set(1.0);
            f();
            self.dc().EndDraw(None, None)
        }
    }

    /// Desenha um quadro numa janela. Erro aqui significa placa de vídeo perdida.
    pub fn paint(&self, t: &mut Target, w: u32, h: u32, scale: f32, f: impl FnOnce()) -> Result<()> {
        unsafe {
            if t.size != (w, h) {
                t.sc.ResizeBuffers(0, w.max(1), h.max(1), DXGI_FORMAT_UNKNOWN, DXGI_SWAP_CHAIN_FLAG(0))?;
                t.size = (w, h);
            }
            let surf: IDXGISurface = t.sc.GetBuffer(0)?;
            let props = Self::props(D2D1_BITMAP_OPTIONS_TARGET | D2D1_BITMAP_OPTIONS_CANNOT_DRAW);
            let bmp = self.dc().CreateBitmapFromDxgiSurface(&surf, Some(&props))?;
            self.dc().SetTarget(&bmp);
            let done = self.draw(scale, f);
            self.dc().SetTarget(None);
            done?;
            t.sc.Present(0, DXGI_PRESENT(0)).ok()
        }
    }

    /// O último quadro que a janela mostrou, em BGRA. Só para os testes olharem.
    pub fn grab(&self, t: &Target) -> Result<Vec<u8>> {
        unsafe {
            let surf: IDXGISurface = t.sc.GetBuffer(1)?;
            let shown =
                self.dc().CreateBitmapFromDxgiSurface(&surf, Some(&Self::props(D2D1_BITMAP_OPTIONS_CANNOT_DRAW)))?;
            self.pixels(&shown, t.size.0, t.size.1)
        }
    }

    fn pixels(&self, from: &ID2D1Bitmap1, w: u32, h: u32) -> Result<Vec<u8>> {
        unsafe {
            let size = D2D_SIZE_U { width: w, height: h };
            let props = Self::props(D2D1_BITMAP_OPTIONS_CPU_READ | D2D1_BITMAP_OPTIONS_CANNOT_DRAW);
            let read = self.dc().CreateBitmap(size, None, 0, &props)?;
            read.CopyFromBitmap(None, from, None)?;
            let map = read.Map(D2D1_MAP_OPTIONS_READ)?;
            let mut out = Vec::with_capacity((w * h * 4) as usize);
            for y in 0..h as usize {
                out.extend_from_slice(std::slice::from_raw_parts(map.bits.add(y * map.pitch as usize), w as usize * 4));
            }
            read.Unmap()?;
            Ok(out)
        }
    }

    /// Desenha fora da tela e devolve os pixels BGRA.
    pub fn offscreen(&self, w: u32, h: u32, scale: f32, f: impl FnOnce()) -> Result<Vec<u8>> {
        unsafe {
            let size = D2D_SIZE_U { width: w, height: h };
            let bmp = self.dc().CreateBitmap(size, None, 0, &Self::props(D2D1_BITMAP_OPTIONS_TARGET))?;
            self.dc().SetTarget(&bmp);
            let done = self.draw(scale, f);
            self.dc().SetTarget(None);
            done?;
            self.pixels(&bmp, w, h)
        }
    }

    // ------------------------------------------------------------ desenho

    /// Multiplica a opacidade de tudo que `f` desenhar.
    pub fn fade(&self, a: f32, f: impl FnOnce()) {
        let old = self.alpha.get();
        self.alpha.set(old * a);
        f();
        self.alpha.set(old);
    }

    pub fn clip(&self, rc: R, f: impl FnOnce()) {
        unsafe {
            self.dc().PushAxisAlignedClip(&rc.d2d(), D2D1_ANTIALIAS_MODE_PER_PRIMITIVE);
            f();
            self.dc().PopAxisAlignedClip();
        }
    }

    pub fn shift(&self, dx: f32, dy: f32, f: impl FnOnce()) {
        unsafe {
            let mut old = Matrix3x2::default();
            self.dc().GetTransform(&mut old);
            let mut m = old;
            m.M31 += dx * old.M11;
            m.M32 += dy * old.M22;
            self.dc().SetTransform(&m);
            f();
            self.dc().SetTransform(&old);
        }
    }

    /// Aumenta ou encolhe, a partir da origem, tudo que `f` desenhar.
    pub fn zoom(&self, k: f32, f: impl FnOnce()) {
        unsafe {
            let mut old = Matrix3x2::default();
            self.dc().GetTransform(&mut old);
            self.dc().SetTransform(&Matrix3x2 { M11: old.M11 * k, M22: old.M22 * k, ..old });
            f();
            self.dc().SetTransform(&old);
        }
    }

    /// Desenha `f` (do canto 0,0 até o tamanho de `rc`) uma vez e, daí em diante, só cola o
    /// resultado. `key` muda quando o desenho muda.
    pub fn stamp(&self, key: u64, rc: R, f: impl FnOnce()) {
        let s = self.scale.get();
        let (w, h) = (((rc.w * s).ceil() as u32).max(1), ((rc.h * s).ceil() as u32).max(1));
        let key = {
            let mut k = std::hash::DefaultHasher::new();
            (key, w, h, s.to_bits()).hash(&mut k);
            k.finish()
        };
        let known = self.stamps.borrow().get(&key).cloned();
        let made = known.or_else(|| {
            let b = self.press(w, h, s, f)?;
            let mut all = self.stamps.borrow_mut();
            if all.len() >= 48 {
                all.clear();
            }
            all.insert(key, b.clone());
            Some(b)
        });
        let Some(b) = made else { return };
        unsafe {
            let mut m = Matrix3x2::default();
            self.dc().GetTransform(&mut m);
            let (mut x, mut y) = (rc.x, rc.y);
            if m.M11 == s {
                // parado ou rolando: pixel com pixel, sem borrar
                (x, y) = (((m.M31 + x * s).round() - m.M31) / s, ((m.M32 + y * s).round() - m.M32) / s);
            }
            let to = r(x, y, w as f32 / s, h as f32 / s).d2d();
            self.dc().DrawBitmap(&b, Some(&to), self.alpha.get(), D2D1_INTERPOLATION_MODE_LINEAR, None, None);
        }
    }

    fn press(&self, w: u32, h: u32, s: f32, f: impl FnOnce()) -> Option<ID2D1Bitmap1> {
        if self.aside.get() {
            return None; // um carimbo dentro do outro não existe
        }
        unsafe {
            let size = D2D_SIZE_U { width: w, height: h };
            let b = self.side.CreateBitmap(size, None, 0, &Self::props(D2D1_BITMAP_OPTIONS_TARGET)).ok()?;
            self.side.SetTarget(&b);
            let alpha = self.alpha.get();
            self.aside.set(true);
            let done = self.draw(s, f);
            self.aside.set(false);
            self.alpha.set(alpha);
            self.side.SetTarget(None);
            done.ok().map(|_| b)
        }
    }

    /// Pincel de degradê de um ponto a outro, com a opacidade do momento.
    fn blend(&self, a: (f32, f32), b: (f32, f32), stops: &[(f32, Col)]) -> Option<ID2D1LinearGradientBrush> {
        let mut k = std::hash::DefaultHasher::new();
        for (p, c) in stops {
            [*p, c.r, c.g, c.b, c.a].map(f32::to_bits).hash(&mut k);
        }
        let k = k.finish();
        let rt: &ID2D1RenderTarget = self.dc();
        unsafe {
            let known = self.grads.borrow().get(&k).cloned();
            let col = match known {
                Some(c) => c,
                None => {
                    let s: Vec<_> = stops
                        .iter()
                        .map(|(p, c)| D2D1_GRADIENT_STOP {
                            position: *p,
                            color: D2D1_COLOR_F { r: c.r, g: c.g, b: c.b, a: c.a },
                        })
                        .collect();
                    let c = rt.CreateGradientStopCollection(&s, D2D1_GAMMA_2_2, D2D1_EXTEND_MODE_CLAMP).ok()?;
                    let mut all = self.grads.borrow_mut();
                    if all.len() >= 200 {
                        all.clear();
                    }
                    all.insert(k, c.clone());
                    c
                }
            };
            let p = D2D1_LINEAR_GRADIENT_BRUSH_PROPERTIES {
                startPoint: Vector2 { X: a.0, Y: a.1 },
                endPoint: Vector2 { X: b.0, Y: b.1 },
            };
            let b = rt.CreateLinearGradientBrush(&p, None, &col).ok()?;
            b.SetOpacity(self.alpha.get());
            Some(b)
        }
    }

    fn ink(&self, c: Col) -> &ID2D1SolidColorBrush {
        unsafe { self.brush.SetColor(&D2D1_COLOR_F { r: c.r, g: c.g, b: c.b, a: c.a * self.alpha.get() }) };
        &self.brush
    }

    /// Troca fontes e cantos. Vale para o que for desenhado depois.
    pub fn set_look(&self, l: Look) -> Look {
        self.look.replace(l)
    }

    /// Degradê vertical de `y0` a `y1`, em paradas (posição, cor).
    pub fn grad(&self, rc: R, rad: f32, y0: f32, y1: f32, stops: &[(f32, Col)]) {
        let rad = rad * self.look.get().round();
        let Some(b) = self.blend((0.0, y0), (0.0, y1), stops) else { return };
        let rr = D2D1_ROUNDED_RECT { rect: rc.d2d(), radiusX: rad, radiusY: rad };
        unsafe { self.dc().FillRoundedRectangle(&rr, &b) };
    }

    pub fn rect(&self, rc: R, rad: f32, c: Col) {
        let rad = rad * self.look.get().round();
        unsafe {
            if rad <= 0.0 {
                self.dc().FillRectangle(&rc.d2d(), self.ink(c));
            } else {
                let rr = D2D1_ROUNDED_RECT { rect: rc.d2d(), radiusX: rad, radiusY: rad };
                self.dc().FillRoundedRectangle(&rr, self.ink(c));
            }
        }
    }

    pub fn stroke(&self, rc: R, rad: f32, c: Col, w: f32) {
        let rad = rad * self.look.get().round();
        let rr = D2D1_ROUNDED_RECT { rect: rc.inset(w / 2.0).d2d(), radiusX: rad, radiusY: rad };
        unsafe { self.dc().DrawRoundedRectangle(&rr, self.ink(c), w, None) };
    }

    /// Contorno com a luz em diagonal, do canto de cima à esquerda ao de baixo à direita.
    pub fn sheen(&self, rc: R, rad: f32, w: f32, stops: &[(f32, Col)]) {
        let rad = rad * self.look.get().round();
        let Some(b) = self.blend((rc.x, rc.y), (rc.right(), rc.bottom()), stops) else { return };
        let rr = D2D1_ROUNDED_RECT { rect: rc.inset(w / 2.0).d2d(), radiusX: rad, radiusY: rad };
        unsafe { self.dc().DrawRoundedRectangle(&rr, &b, w, None) };
    }

    /// Abre um buraco transparente (as miniaturas do DWM aparecem por ele).
    /// Troca o que estiver nestes lugares por `c`, mesmo transparente. Todos de uma vez: cada ida e
    /// volta do modo de pintura faz a placa parar.
    pub fn holes(&self, all: impl Iterator<Item = R>, rad: f32, c: Col) {
        unsafe {
            self.dc().SetPrimitiveBlend(D2D1_PRIMITIVE_BLEND_COPY);
            all.for_each(|rc| self.rect(rc, rad, c));
            self.dc().SetPrimitiveBlend(D2D1_PRIMITIVE_BLEND_SOURCE_OVER);
        }
    }

    pub fn line(&self, a: (f32, f32), b: (f32, f32), c: Col, w: f32) {
        unsafe {
            self.dc().DrawLine(Vector2 { X: a.0, Y: a.1 }, Vector2 { X: b.0, Y: b.1 }, self.ink(c), w, None);
        }
    }

    /// Polígono cheio de uma cor só.
    pub fn shape(&self, pts: &[(f32, f32)], c: Col) {
        let made = (|| unsafe {
            let v: Vec<Vector2> = pts.iter().map(|p| Vector2 { X: p.0, Y: p.1 }).collect();
            let geo = self.dc().GetFactory()?.CreatePathGeometry()?;
            let sink = geo.Open()?;
            sink.BeginFigure(*v.first().ok_or(E_FAIL)?, D2D1_FIGURE_BEGIN_FILLED);
            sink.AddLines(&v[1..]);
            sink.EndFigure(D2D1_FIGURE_END_CLOSED);
            sink.Close()?;
            Ok::<_, Error>(geo)
        })();
        if let Ok(geo) = made {
            unsafe { self.dc().FillGeometry(&geo, self.ink(c), None) };
        }
    }

    pub fn dot(&self, x: f32, y: f32, rad: f32, c: Col) {
        let e = D2D1_ELLIPSE { point: Vector2 { X: x, Y: y }, radiusX: rad, radiusY: rad };
        unsafe { self.dc().FillEllipse(&e, self.ink(c)) };
    }

    pub fn image(&self, img: &Img, rc: R, rad: f32) {
        let rc = self.snap(rc);
        self.window(img, rc, rc, rad);
    }

    /// Leva uma imagem pequena e parada para cima dos pixels da tela: entre dois, ela borra.
    fn snap(&self, rc: R) -> R {
        let s = self.scale.get();
        let mut m = Matrix3x2::default();
        unsafe { self.dc().GetTransform(&mut m) };
        let (x, y) = (m.M31 + rc.x * s, m.M32 + rc.y * s);
        // o que está parado tem medida redonda; no meio de um movimento, prender faria tremer
        let still = |v: f32| (v / s * 4.0 - (v / s * 4.0).round()).abs() < 0.01;
        if m.M11 != s || rc.w * s > SMALL || !still(x) || !still(y) {
            return rc;
        }
        let px = |v: f32| (v * s).round().max(1.0) / s;
        r((x.round() - m.M31) / s, (y.round() - m.M32) / s, px(rc.w), px(rc.h))
    }

    /// Mostra em `rc` o pedaço de `img` que estaria ali se ela cobrisse `whole`.
    pub fn window(&self, img: &Img, whole: R, rc: R, rad: f32) {
        let rad = rad * self.look.get().round();
        let Some(br) = self.photo(img, whole) else { return };
        let rr = D2D1_ROUNDED_RECT { rect: rc.d2d(), radiusX: rad, radiusY: rad };
        unsafe { self.dc().FillRoundedRectangle(&rr, &br) };
    }

    /// Pinta o polígono com o pedaço de `img` que cobre `whole`.
    pub fn poly(&self, pts: &[(f32, f32)], img: &Img, whole: R) {
        let v: Vec<Vector2> = pts.iter().map(|p| Vector2 { X: p.0, Y: p.1 }).collect();
        let (Some(br), Some(first)) = (self.photo(img, whole), v.first()) else { return };
        let made = (|| unsafe {
            let geo = self.dc().GetFactory()?.CreatePathGeometry()?;
            let sink = geo.Open()?;
            sink.BeginFigure(*first, D2D1_FIGURE_BEGIN_FILLED);
            sink.AddLines(&v[1..]);
            sink.EndFigure(D2D1_FIGURE_END_CLOSED);
            sink.Close()?;
            Ok::<_, Error>(geo)
        })();
        if let Ok(geo) = made {
            unsafe { self.dc().FillGeometry(&geo, &br, None) };
        }
    }

    /// Pincel com `img` cobrindo `whole` sem distorcer.
    fn photo(&self, img: &Img, whole: R) -> Option<ID2D1BitmapBrush1> {
        let mut cache = self.bmps.borrow_mut();
        let now = self.uses.get().wrapping_add(1);
        self.uses.set(now);
        if cache.len() > 260 {
            // sai o que não é usado há tempo; esvaziar tudo obrigaria a reenviar a tela inteira
            let mut old: Vec<u32> = cache.values().map(|v: &(_, u32)| v.1).collect();
            old.sort_unstable();
            let cut = old[old.len() - 160];
            cache.retain(|_, v| v.1 >= cut);
        }
        if img.w == 0 || img.h == 0 || img.px.len() < img.w as usize * img.h as usize * 4 {
            return None;
        }
        // Reduzir muito na placa deixa serrilhado: ícones e capas vão já no tamanho final.
        let to = (whole.w / img.w as f32).max(whole.h / img.h as f32) * self.scale.get();
        let small = |v: u32| ((v as f32 * to).round() as u32).max(1);
        let cut = to < 0.95 && small(img.w).max(small(img.h)) as f32 <= SMALL && img.w.max(img.h) <= 512;
        let key = (img.id, if cut { small(img.w) } else { 0 });
        let less;
        let img = if cut && !cache.contains_key(&key) {
            less = shrink(img, small(img.w), small(img.h));
            &*less
        } else {
            img
        };
        if !cache.contains_key(&key) {
            let size = D2D_SIZE_U { width: img.w, height: img.h };
            let props = Self::props(D2D1_BITMAP_OPTIONS_NONE);
            let b = unsafe { self.dc().CreateBitmap(size, Some(img.px.as_ptr().cast()), img.w * 4, &props) }.ok()?;
            cache.insert(key, (b, now));
        }
        if let Some(v) = cache.get_mut(&key) {
            v.1 = now;
        }
        let size = unsafe { cache[&key].0.GetPixelSize() };
        let (iw, ih) = (size.width as f32, size.height as f32);
        let k = (whole.w / iw).max(whole.h / ih);
        unsafe {
            let br = self.dc().CreateBitmapBrush(&cache[&key].0, None, None).ok()?;
            br.SetInterpolationMode1(D2D1_INTERPOLATION_MODE_HIGH_QUALITY_CUBIC);
            br.SetOpacity(self.alpha.get());
            br.SetTransform(&Matrix3x2 {
                M11: k,
                M12: 0.0,
                M21: 0.0,
                M22: k,
                M31: whole.x + (whole.w - iw * k) / 2.0,
                M32: whole.y + (whole.h - ih * k) / 2.0,
            });
            Some(br)
        }
    }

    // ------------------------------------------------------------ texto

    /// A família pedida ou, no Windows 10, a que ele tem no lugar: os ícones usam os mesmos códigos.
    fn familia(&self, name: &'static str) -> &'static str {
        let old = match name {
            "Segoe Fluent Icons" => "Segoe MDL2 Assets",
            "Segoe UI Variable Display" | "Segoe UI Variable Text" => "Segoe UI",
            "Cascadia Mono" => "Consolas",
            _ => return name,
        };
        if cfg!(debug_assertions) && std::env::var_os("ROVY_WIN10").is_some() {
            return old; // só para testes: desenha como lá
        }
        let has = || unsafe {
            let mut all = None;
            self.dw.GetSystemFontCollection(&mut all, false)?;
            let (mut at, mut yes) = (0, false.into());
            all.ok_or(E_FAIL)?.FindFamilyName(&HSTRING::from(name), &mut at, &mut yes)?;
            Ok::<_, Error>(yes.as_bool())
        };
        if has().unwrap_or(true) { name } else { old }
    }

    fn format(&self, s: Sty) -> Result<IDWriteTextFormat> {
        let look = self.look.get();
        let key = (look, s.f, (s.s * 10.0) as u32, s.w);
        if let Some(f) = self.fmts.borrow().get(&key) {
            return Ok(f.clone());
        }
        // relógio grande em peso leve, como o vidro da época pedia
        let thin = look.glossy() && look != Look::Luna && s.f == Fam::Dial && s.s >= 26.0;
        let weight = if thin { 300 } else { s.w };
        let name = match s.f {
            Fam::Dial => look.fonts().0,
            Fam::Text => look.fonts().1,
            Fam::Icon => "Segoe Fluent Icons",
        };
        unsafe {
            let f = self.dw.CreateTextFormat(
                &HSTRING::from(self.familia(name)),
                None,
                DWRITE_FONT_WEIGHT(weight),
                DWRITE_FONT_STYLE_NORMAL,
                DWRITE_FONT_STRETCH_NORMAL,
                s.s,
                w!("pt-BR"),
            )?;
            self.fmts.borrow_mut().insert(key, f.clone());
            Ok(f)
        }
    }

    fn layout(&self, t: &str, w: f32, h: f32, s: Sty, wrap: bool, al: Al) -> Result<IDWriteTextLayout> {
        let mut k = std::hash::DefaultHasher::new();
        let nums = (w.to_bits(), h.to_bits(), s.s.to_bits(), s.w);
        (t, nums, s.f, wrap, al as u8, self.look.get()).hash(&mut k);
        let k = k.finish();
        let now = self.texts_used.get().wrapping_add(1);
        self.texts_used.set(now);
        let mut all = self.texts.borrow_mut();
        if let Some(v) = all.get_mut(&k) {
            v.1 = now;
            return Ok(v.0.clone());
        }
        if all.len() >= 400 {
            all.retain(|_, v| now.wrapping_sub(v.1) < 250);
        }
        let l = self.compose(t, w, h, s, wrap, al)?;
        all.insert(k, (l.clone(), now));
        Ok(l)
    }

    fn compose(&self, t: &str, w: f32, h: f32, s: Sty, wrap: bool, al: Al) -> Result<IDWriteTextLayout> {
        unsafe {
            let u: Vec<u16> = t.encode_utf16().collect();
            let l = self.dw.CreateTextLayout(&u, &self.format(s)?, w.max(0.0), h.max(0.0))?;
            if !wrap {
                l.SetWordWrapping(DWRITE_WORD_WRAPPING_NO_WRAP)?;
            }
            let dots = self.dw.CreateEllipsisTrimmingSign(&l)?;
            l.SetTrimming(
                &DWRITE_TRIMMING { granularity: DWRITE_TRIMMING_GRANULARITY_CHARACTER, ..Default::default() },
                &dots,
            )?;
            l.SetTextAlignment(match al {
                Al::L => DWRITE_TEXT_ALIGNMENT_LEADING,
                Al::C => DWRITE_TEXT_ALIGNMENT_CENTER,
                Al::R => DWRITE_TEXT_ALIGNMENT_TRAILING,
            })?;
            if !wrap {
                l.SetParagraphAlignment(DWRITE_PARAGRAPH_ALIGNMENT_CENTER)?;
            }
            Ok(l)
        }
    }

    /// Uma linha, centrada na vertical, com reticências se não couber.
    pub fn text(&self, t: &str, rc: R, s: Sty, c: Col, al: Al) {
        if t.is_empty() || rc.w <= 0.0 {
            return;
        }
        let Ok(l) = self.layout(t, rc.w, rc.h, s, false, al) else { return };
        unsafe {
            self.dc().DrawTextLayout(
                Vector2 { X: rc.x, Y: rc.y },
                &l,
                self.ink(c),
                D2D1_DRAW_TEXT_OPTIONS_ENABLE_COLOR_FONT,
            );
        }
    }

    /// Texto com quebra de linha. Devolve a altura usada.
    pub fn para(&self, t: &str, x: f32, y: f32, w: f32, s: Sty, c: Col) -> f32 {
        let Ok(l) = self.layout(t, w, 2000.0, s, true, Al::L) else { return 0.0 };
        unsafe {
            let mut m = DWRITE_TEXT_METRICS::default();
            let _ = l.GetMetrics(&mut m);
            self.dc().DrawTextLayout(Vector2 { X: x, Y: y }, &l, self.ink(c), D2D1_DRAW_TEXT_OPTIONS_ENABLE_COLOR_FONT);
            m.height
        }
    }

    /// Altura que `para` usaria.
    pub fn tall(&self, t: &str, w: f32, s: Sty) -> f32 {
        let Ok(l) = self.layout(t, w, 2000.0, s, true, Al::L) else { return 0.0 };
        let mut m = DWRITE_TEXT_METRICS::default();
        unsafe {
            let _ = l.GetMetrics(&mut m);
        }
        m.height
    }

    pub fn width(&self, t: &str, s: Sty) -> f32 {
        let Ok(l) = self.layout(t, 10_000.0, 100.0, s, false, Al::L) else { return 0.0 };
        let mut m = DWRITE_TEXT_METRICS::default();
        unsafe {
            let _ = l.GetMetrics(&mut m);
        }
        m.widthIncludingTrailingWhitespace.ceil()
    }

    pub fn icon(&self, g: char, rc: R, size: f32, c: Col) {
        self.text(g.encode_utf8(&mut [0; 4]), rc, Sty { f: Fam::Icon, s: size, w: 400 }, c, Al::C);
    }
}

/// Desfoca (três passadas de caixa ficam quase iguais a um gaussiano).
/// Até este lado, em pixels da tela, uma imagem é reduzida antes de ir para a placa.
const SMALL: f32 = 200.0;

/// Reduz pela média da área: cada pixel final junta todos os que ficam sob ele.
pub fn shrink(img: &Img, w: u32, h: u32) -> Arc<Img> {
    let (w, h) = (w.clamp(1, img.w), h.clamp(1, img.h));
    // (primeiro pixel, pesos) de cada posição final
    let spans = |from: u32, to: u32| -> Vec<(usize, Vec<f32>)> {
        let k = from as f32 / to as f32;
        (0..to)
            .map(|i| {
                let (a, b) = (i as f32 * k, ((i + 1) as f32 * k).min(from as f32));
                let first = a as usize;
                let last = (b.ceil() as usize).clamp(first + 1, from as usize);
                let part = |j: usize| ((b.min(j as f32 + 1.0) - a.max(j as f32)).max(0.0)) / (b - a);
                (first, (first..last).map(part).collect())
            })
            .collect()
    };
    let (cols, rows) = (spans(img.w, w), spans(img.h, h));
    let row = img.w as usize * 4;
    let mut px = Vec::with_capacity((w * h * 4) as usize);
    for (y, wy) in &rows {
        for (x, wx) in &cols {
            let mut sum = [0f32; 4];
            for (j, a) in wy.iter().enumerate() {
                for (i, b) in wx.iter().enumerate() {
                    let at = (y + j) * row + (x + i) * 4;
                    for (s, v) in sum.iter_mut().zip(&img.px[at..at + 4]) {
                        *s += f32::from(*v) * a * b;
                    }
                }
            }
            px.extend(sum.map(|v| v.round().clamp(0.0, 255.0) as u8));
        }
    }
    Img::new(w, h, px)
}

pub fn blur(img: &Img, rad: usize) -> Arc<Img> {
    let (w, h) = (img.w as usize, img.h as usize);
    let mut a: Vec<f32> = img.px.iter().map(|v| *v as f32).collect();
    let mut b = a.clone();
    let mut pass = |n: usize, lines: usize, step: usize, jump: usize| {
        for l in 0..lines {
            for i in 0..n {
                let (lo, hi) = (i.saturating_sub(rad), (i + rad).min(n - 1));
                for k in 0..4 {
                    let sum: f32 = (lo..=hi).map(|j| a[(l * jump + j * step) * 4 + k]).sum();
                    b[(l * jump + i * step) * 4 + k] = sum / (hi - lo + 1) as f32;
                }
            }
        }
        std::mem::swap(&mut a, &mut b);
    };
    for _ in 0..3 {
        pass(w, h, 1, w);
        pass(h, w, w, 1);
    }
    Img::new(img.w, img.h, a.iter().map(|v| v.round() as u8).collect())
}

#[cfg(test)]
mod shrink_tests {
    use super::*;

    #[test]
    fn reduzir_guarda_a_media_e_nao_le_fora() {
        // xadrez preto e branco vira cinza por igual
        let px: Vec<u8> = (0..64u32).flat_map(|i| [if (i % 8 + i / 8) % 2 == 0 { 0 } else { 200 }; 4]).collect();
        let i = shrink(&Img::new(8, 8, px), 4, 4);
        assert!((i.w, i.h) == (4, 4) && i.px.iter().all(|v| *v == 100));
        for (w, h, a, b) in [(7, 3, 5, 2), (1, 1, 9, 9), (96, 96, 25, 25), (256, 1, 31, 1)] {
            let i = shrink(&Img::new(w, h, vec![77; (w * h * 4) as usize]), a, b);
            assert!(i.w <= w && i.px.iter().all(|v| *v == 77), "{w}x{h}");
        }
    }
}
