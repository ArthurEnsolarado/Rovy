//! Vídeo pelo Media Foundation, decodificado na placa, e GIF quadro a quadro.

use super::palco::Placa;
use crate::idioma::tr;
use std::sync::Arc;
use std::sync::atomic::{AtomicU32, Ordering::Relaxed};
use std::time::Duration;
use windows::Win32::Foundation::*;
use windows::Win32::Graphics::Direct2D::Common::*;
use windows::Win32::Graphics::Direct2D::*;
use windows::Win32::Graphics::Direct3D11::ID3D11Texture2D;
use windows::Win32::Graphics::Dxgi::Common::*;
use windows::Win32::Graphics::Dxgi::IDXGISurface;
use windows::Win32::Graphics::Imaging::*;
use windows::Win32::Media::MediaFoundation::*;
use windows::Win32::System::Com::StructuredStorage::*;
use windows::Win32::System::Com::*;
use windows::core::*;

const PRONTO: u32 = 1;
const ERRO: u32 = 2;

#[implement(IMFMediaEngineNotify)]
struct Ouvido(Arc<AtomicU32>);

impl IMFMediaEngineNotify_Impl for Ouvido_Impl {
    fn EventNotify(&self, event: u32, _: usize, _: u32) -> Result<()> {
        match MF_MEDIA_ENGINE_EVENT(event as i32) {
            MF_MEDIA_ENGINE_EVENT_LOADEDMETADATA => _ = self.0.fetch_or(PRONTO, Relaxed),
            MF_MEDIA_ENGINE_EVENT_ERROR => _ = self.0.fetch_or(ERRO, Relaxed),
            _ => {}
        }
        Ok(())
    }
}

pub struct Filme {
    e: IMFMediaEngine,
    est: Arc<AtomicU32>,
    pts: i64,
    set: (u32, u32),
}

impl Filme {
    pub fn new(p: &Placa, file: &str) -> Result<Filme> {
        unsafe {
            MFStartup(MF_VERSION, MFSTARTUP_FULL)?;
            let (mut token, mut mgr) = (0, None);
            MFCreateDXGIDeviceManager(&mut token, &mut mgr)?;
            let mgr: IMFDXGIDeviceManager = mgr.ok_or(E_FAIL)?;
            mgr.ResetDevice(&p.dev, token)?;
            let est = Arc::new(AtomicU32::new(0));
            let ear: IMFMediaEngineNotify = Ouvido(est.clone()).into();
            let mut a = None;
            MFCreateAttributes(&mut a, 3)?;
            let a: IMFAttributes = a.ok_or(E_FAIL)?;
            a.SetUnknown(&MF_MEDIA_ENGINE_DXGI_MANAGER, &mgr)?;
            a.SetUnknown(&MF_MEDIA_ENGINE_CALLBACK, &ear)?;
            a.SetUINT32(&MF_MEDIA_ENGINE_VIDEO_OUTPUT_FORMAT, DXGI_FORMAT_B8G8R8A8_UNORM.0 as u32)?;
            let f: IMFMediaEngineClassFactory =
                CoCreateInstance(&CLSID_MFMediaEngineClassFactory, None, CLSCTX_INPROC_SERVER)?;
            let e = f.CreateInstance(0, &a)?;
            e.SetMuted(true)?;
            e.SetLoop(true)?;
            e.SetAutoPlay(true)?;
            e.SetSource(&BSTR::from(file))?;
            Ok(Filme { e, est, pts: -1, set: (u32::MAX, 0) })
        }
    }

    pub fn tamanho(&self) -> Option<(f32, f32)> {
        if self.est.load(Relaxed) & PRONTO == 0 {
            return None;
        }
        let (mut w, mut h) = (0, 0);
        unsafe { self.e.GetNativeVideoSize(Some(&mut w), Some(&mut h)) }.ok()?;
        (w > 0 && h > 0).then_some((w as f32, h as f32))
    }

    /// Tem som mas não tem imagem?
    pub fn cego(&self) -> bool {
        self.est.load(Relaxed) & PRONTO != 0 && !unsafe { self.e.HasVideo() }.as_bool()
    }

    pub fn erro(&self) -> Option<String> {
        if self.est.load(Relaxed) & ERRO == 0 {
            // só som também não serve de papel de parede
            return self.cego().then(|| tr("Esse arquivo não tem imagem").into());
        }
        let code = unsafe { self.e.GetError().map(|e| e.GetErrorCode()) }.unwrap_or_default();
        Some(match i32::from(code) {
            4 => tr("O Windows não sabe tocar esse vídeo. Tente outro formato, como MP4").into(),
            _ => tr("Não deu para tocar esse vídeo").into(),
        })
    }

    pub fn ajustar(&mut self, volume: u32, speed: u32) {
        if self.set == (volume, speed) || self.est.load(Relaxed) & PRONTO == 0 {
            return;
        }
        self.set = (volume, speed);
        unsafe {
            // o ouvido percebe metade do volume bem antes da metade do número
            let _ = self.e.SetVolume((f64::from(volume) / 100.0).powi(2));
            let _ = self.e.SetMuted(volume == 0);
            let _ = self.e.SetDefaultPlaybackRate(f64::from(speed) / 100.0);
            let _ = self.e.SetPlaybackRate(f64::from(speed) / 100.0);
        }
    }

    pub fn tocar(&self, on: bool) {
        unsafe {
            let _ = if on { self.e.Play() } else { self.e.Pause() };
        }
    }

    /// Há um quadro novo?
    pub fn novo(&mut self) -> bool {
        // S_FALSE ("nada novo") também conta como sucesso para a versão pronta: é preciso ver o código
        let mut t = 0;
        let r = unsafe { (Interface::vtable(&self.e).OnVideoStreamTick)(self.e.as_raw(), &mut t) };
        r == S_OK && t != std::mem::replace(&mut self.pts, t)
    }

    /// Falso se o quadro ainda não estava pronto (acontece ao recomeçar): vale o que já se via.
    pub fn pintar(
        &self,
        p: &Placa,
        t: &ID3D11Texture2D,
        size: (u32, u32),
        src: [f32; 4],
        dst: [f32; 4],
    ) -> Result<bool> {
        if dst != [0.0, 0.0, 1.0, 1.0] {
            p.limpar(t)?;
        }
        let px = |v: f32, n: u32| (v * n as f32).round() as i32;
        let d = RECT {
            left: px(dst[0], size.0),
            top: px(dst[1], size.1),
            right: px(dst[2], size.0),
            bottom: px(dst[3], size.1),
        };
        if d.right <= d.left || d.bottom <= d.top {
            return Ok(true);
        }
        let s = MFVideoNormalizedRect { left: src[0], top: src[1], right: src[2], bottom: src[3] };
        let black = MFARGB { rgbAlpha: 255, ..Default::default() };
        match unsafe { self.e.TransferVideoFrame(t, Some(&s), &d, Some(&black)) } {
            Err(e) if e.code() == SEM_QUADRO => Ok(false),
            r => r.map(|_| true),
        }
    }
}

/// "Não há quadro na fila": passa sozinho no próximo.
const SEM_QUADRO: HRESULT = HRESULT(0xC00D4E26_u32 as i32);

impl Drop for Filme {
    fn drop(&mut self) {
        unsafe {
            let _ = self.e.Shutdown();
            let _ = MFShutdown();
        }
    }
}

// ---------------------------------------------------------------- GIF

/// Um GIF de até 4096 de lado. Só o quadro da vez fica na memória, não o filme inteiro.
pub struct Gif {
    wic: IWICImagingFactory,
    dec: IWICBitmapDecoder,
    n: u32,
    i: u32,
    pub w: u32,
    pub h: u32,
    px: Vec<u8>,
    /// O que apagar antes do próximo quadro.
    depois: Depois,
    na_placa: Option<ID2D1Bitmap1>,
}

enum Depois {
    Nada,
    Apagar([u32; 4]),
    Voltar(Vec<u8>),
}

impl Gif {
    pub fn new(file: &str) -> Result<Gif> {
        unsafe {
            let wic: IWICImagingFactory = CoCreateInstance(&CLSID_WICImagingFactory, None, CLSCTX_INPROC_SERVER)?;
            let dec = wic.CreateDecoderFromFilename(
                &HSTRING::from(file),
                None,
                GENERIC_READ,
                WICDecodeMetadataCacheOnDemand,
            )?;
            let m = dec.GetMetadataQueryReader()?;
            let (mut w, mut h) =
                (num(&m, w!("/logscrdesc/Width")).unwrap_or(0), num(&m, w!("/logscrdesc/Height")).unwrap_or(0));
            if w == 0 || h == 0 {
                dec.GetFrame(0)?.GetSize(&mut w, &mut h)?;
            }
            let n = dec.GetFrameCount()?;
            if n == 0 || w == 0 || h == 0 || w > 4096 || h > 4096 {
                return Err(E_INVALIDARG.into());
            }
            let px = vec![0; (w * h * 4) as usize];
            Ok(Gif { wic, dec, n, i: 0, w, h, px, depois: Depois::Nada, na_placa: None })
        }
    }

    /// Monta o próximo quadro e devolve quanto ele fica na tela.
    pub fn proximo(&mut self) -> Result<Duration> {
        unsafe {
            if self.i == 0 {
                self.px.fill(0);
                self.depois = Depois::Nada;
            }
            match std::mem::replace(&mut self.depois, Depois::Nada) {
                Depois::Nada => {}
                Depois::Apagar([x, y, w, h]) => {
                    for j in y..y + h {
                        let at = ((j * self.w + x) * 4) as usize;
                        self.px[at..at + (w * 4) as usize].fill(0);
                    }
                }
                Depois::Voltar(old) => self.px = old,
            }
            let f = self.dec.GetFrame(self.i)?;
            let m = f.GetMetadataQueryReader()?;
            let get = |k| num(&m, k).unwrap_or(0);
            let (x, y) = (get(w!("/imgdesc/Left")), get(w!("/imgdesc/Top")));
            let (mut w, mut h) = (0, 0);
            f.GetSize(&mut w, &mut h)?;
            // navegadores tratam 0 e 1 como 100 ms; os GIFs antigos contam com isso
            let wait = match get(w!("/grctlext/Delay")) {
                0 | 1 => 100,
                n => u64::from(n) * 10,
            };
            let conv = self.wic.CreateFormatConverter()?;
            let (kind, pal) = (WICBitmapDitherTypeNone, WICBitmapPaletteTypeCustom);
            conv.Initialize(&f, &GUID_WICPixelFormat32bppPBGRA, kind, None, 0.0, pal)?;
            if w == 0 || h == 0 || w > 8192 || h > 8192 {
                return Err(E_INVALIDARG.into());
            }
            let mut new = vec![0u8; (w * h * 4) as usize];
            conv.CopyPixels(std::ptr::null(), w * 4, &mut new)?;
            // o quadro pode sair da tela que o próprio arquivo declarou
            let (cw, ch) = (w.min(self.w.saturating_sub(x)), h.min(self.h.saturating_sub(y)));
            self.depois = match get(w!("/grctlext/Disposal")) {
                2 if cw > 0 && ch > 0 => Depois::Apagar([x, y, cw, ch]),
                3 => Depois::Voltar(self.px.clone()),
                _ => Depois::Nada,
            };
            for j in (0..ch).filter(|_| cw > 0) {
                let from = &new[(j * w * 4) as usize..][..(cw * 4) as usize];
                let at = (((y + j) * self.w + x) * 4) as usize;
                let to = &mut self.px[at..at + (cw * 4) as usize];
                for (a, b) in from.chunks_exact(4).zip(to.chunks_exact_mut(4)) {
                    if a[3] != 0 {
                        b.copy_from_slice(a); // no GIF um ponto é cheio ou vazio
                    }
                }
            }
            self.i = (self.i + 1) % self.n;
            self.na_placa = None;
            Ok(Duration::from_millis(wait))
        }
    }

    pub fn pintar(
        &mut self,
        p: &Placa,
        t: &ID3D11Texture2D,
        size: (u32, u32),
        src: [f32; 4],
        dst: [f32; 4],
    ) -> Result<()> {
        unsafe {
            let dc = p.d2d()?;
            let props = |o| D2D1_BITMAP_PROPERTIES1 {
                pixelFormat: D2D1_PIXEL_FORMAT {
                    format: DXGI_FORMAT_B8G8R8A8_UNORM,
                    alphaMode: D2D1_ALPHA_MODE_PREMULTIPLIED,
                },
                dpiX: 96.0,
                dpiY: 96.0,
                bitmapOptions: o,
                ..Default::default()
            };
            let img = match &self.na_placa {
                Some(b) => b.clone(),
                None => {
                    let s = D2D_SIZE_U { width: self.w, height: self.h };
                    let o = props(D2D1_BITMAP_OPTIONS_NONE);
                    let b = dc.CreateBitmap(s, Some(self.px.as_ptr().cast()), self.w * 4, &o)?;
                    self.na_placa.insert(b).clone()
                }
            };
            let surf: IDXGISurface = t.cast()?;
            let mut o = props(D2D1_BITMAP_OPTIONS_TARGET | D2D1_BITMAP_OPTIONS_CANNOT_DRAW);
            o.pixelFormat.alphaMode = D2D1_ALPHA_MODE_IGNORE;
            dc.SetTarget(&dc.CreateBitmapFromDxgiSurface(&surf, Some(&o))?);
            dc.BeginDraw();
            dc.Clear(Some(&D2D1_COLOR_F { a: 1.0, ..Default::default() }));
            let rc = |v: [f32; 4], w: f32, h: f32| D2D_RECT_F {
                left: v[0] * w,
                top: v[1] * h,
                right: v[2] * w,
                bottom: v[3] * h,
            };
            let (from, to) = (rc(src, self.w as f32, self.h as f32), rc(dst, size.0 as f32, size.1 as f32));
            dc.DrawBitmap(&img, Some(&to), 1.0, D2D1_INTERPOLATION_MODE_LINEAR, Some(&from), None);
            let r = dc.EndDraw(None, None);
            dc.SetTarget(None);
            r
        }
    }
}

fn num(m: &IWICMetadataQueryReader, k: PCWSTR) -> Option<u32> {
    unsafe {
        let mut v = PROPVARIANT::default();
        m.GetMetadataByName(k, &mut v).ok()?;
        PropVariantToUInt32(&v).ok()
    }
}

#[cfg(test)]
pub mod tests {
    use super::*;
    use std::time::Instant;
    use windows::Win32::System::Com::{COINIT_MULTITHREADED, CoInitializeEx};

    /// Um MP4 de verdade, feito pelo Windows: metade de cima vermelha, a de baixo azul, com uma
    /// faixa branca que anda.
    pub fn fazer(file: &str, w: u32, h: u32, fps: u32, frames: u32) -> Result<()> {
        unsafe {
            MFStartup(MF_VERSION, MFSTARTUP_FULL)?;
            let sw = MFCreateSinkWriterFromURL(&HSTRING::from(file), None, None)?;
            let kind = |sub: GUID, bits: u32| -> Result<IMFMediaType> {
                let t = MFCreateMediaType()?;
                t.SetGUID(&MF_MT_MAJOR_TYPE, &MFMediaType_Video)?;
                t.SetGUID(&MF_MT_SUBTYPE, &sub)?;
                t.SetUINT64(&MF_MT_FRAME_SIZE, u64::from(w) << 32 | u64::from(h))?;
                t.SetUINT64(&MF_MT_FRAME_RATE, u64::from(fps) << 32 | 1)?;
                t.SetUINT64(&MF_MT_PIXEL_ASPECT_RATIO, 1 << 32 | 1)?;
                t.SetUINT32(&MF_MT_INTERLACE_MODE, MFVideoInterlace_Progressive.0 as u32)?;
                if bits > 0 {
                    t.SetUINT32(&MF_MT_AVG_BITRATE, bits)?;
                }
                Ok(t)
            };
            let s = sw.AddStream(&kind(MFVideoFormat_H264, w * h * fps / 8)?)?;
            sw.SetInputMediaType(s, &kind(MFVideoFormat_RGB32, 0)?, None)?;
            sw.BeginWriting()?;
            let step = 10_000_000 / i64::from(fps);
            for i in 0..frames {
                let b = MFCreateMemoryBuffer(w * h * 4)?;
                let mut p = std::ptr::null_mut();
                b.Lock(&mut p, None, None)?;
                let px = std::slice::from_raw_parts_mut(p, (w * h * 4) as usize);
                for (y, row) in px.chunks_exact_mut((w * 4) as usize).enumerate() {
                    let up = y as u32 >= h / 2; // RGB32 é guardado de baixo para cima
                    for (x, c) in row.chunks_exact_mut(4).enumerate() {
                        let bar = (x as u32 + w - i * 8 % w) % w < w / 20;
                        let col = if bar {
                            [255; 4]
                        } else if up {
                            [0, 0, 255, 255]
                        } else {
                            [255, 0, 0, 255]
                        };
                        c.copy_from_slice(&col);
                    }
                }
                b.Unlock()?;
                b.SetCurrentLength(w * h * 4)?;
                let m = MFCreateSample()?;
                m.AddBuffer(&b)?;
                m.SetSampleTime(i64::from(i) * step)?;
                m.SetSampleDuration(step)?;
                sw.WriteSample(s, &m)?;
            }
            sw.Finalize()?;
            MFShutdown()
        }
    }

    fn temp(n: &str) -> String {
        std::env::temp_dir().join(format!("rovy-{}-{n}", std::process::id())).to_string_lossy().into_owned()
    }

    /// Para medir à mão: `ROVY_VIDEO=arquivo.mp4 cargo test faz_video -- --ignored`.
    #[test]
    #[ignore]
    fn faz_video_para_medir() {
        let Ok(to) = std::env::var("ROVY_VIDEO") else { return };
        let _ = unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) };
        fazer(&to, 1920, 1080, 60, 300).unwrap();
    }

    #[test]
    fn toca_um_video_e_recomeca() {
        let _ = unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) };
        let file = temp("filme.mp4");
        fazer(&file, 320, 240, 30, 20).unwrap();
        let p = Placa::new().unwrap();
        let mut f = Filme::new(&p, &file).unwrap();
        let t = p.tela_solta(160, 120).unwrap();
        let (mut seen, t0) = (0, Instant::now());
        // 20 quadros dão 0,67 s: passar de 30 prova que voltou ao começo
        while seen < 30 && t0.elapsed() < Duration::from_secs(20) {
            f.ajustar(0, 200);
            assert_eq!(f.erro(), None);
            if f.novo() {
                let full = [0.0, 0.0, 1.0, 1.0];
                seen += u32::from(f.pintar(&p, &t, (160, 120), full, full).unwrap());
            }
            std::thread::sleep(Duration::from_millis(4));
        }
        let (w, _, px) = p.ler(&t).unwrap();
        let at = |x: u32, y: u32| px[((y * w + x) * 4) as usize..][..3].to_vec();
        let red = |c: &[u8]| c[2] > 150 && c[0] < 100;
        let blue = |c: &[u8]| c[0] > 150 && c[2] < 100;
        let count = |y, f: &dyn Fn(&[u8]) -> bool| (0..w).filter(|x| f(&at(*x, y))).count();
        assert_eq!(f.tamanho(), Some((320.0, 240.0)));
        assert!(seen >= 30 && count(20, &red) > 120 && count(100, &blue) > 120, "{seen}");
        drop(f);
        let _ = std::fs::remove_file(file);
    }

    #[test]
    fn video_estragado_vira_aviso() {
        let _ = unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) };
        let file = temp("lixo.mp4");
        std::fs::write(&file, vec![7u8; 5000]).unwrap();
        let p = Placa::new().unwrap();
        let f = Filme::new(&p, &file).unwrap();
        let t0 = Instant::now();
        while f.erro().is_none() && t0.elapsed() < Duration::from_secs(10) {
            std::thread::sleep(Duration::from_millis(10));
        }
        assert!(f.erro().is_some());
        drop(f);
        let _ = std::fs::remove_file(file);
    }

    /// GIF 2x1 com dois quadros: vermelho cheio; depois só o ponto da direita, verde.
    fn gif(disposal: u8, left: u8) -> Vec<u8> {
        let mut b = b"GIF89a\x02\x00\x01\x00\x91\x00\x00".to_vec();
        b.extend([0, 0, 0, 255, 0, 0, 0, 255, 0, 0, 0, 255]); // preto, vermelho, verde, azul
        b.extend([0x21, 0xF9, 4, disposal << 2, 5, 0, 0, 0, 0x2C, 0, 0, 0, 0, 2, 0, 1, 0, 0]);
        b.extend([2, 2, 0x4C, 0x0A, 0]); // limpa, 1, 1, fim
        b.extend([0x21, 0xF9, 4, 0, 0, 0, 0, 0, 0x2C, left, 0, 0, 0, 1, 0, 1, 0, 0]);
        b.extend([2, 2, 0x54, 0x01, 0]); // limpa, 2, fim
        b.push(0x3B);
        b
    }

    #[test]
    fn gif_monta_os_quadros_por_cima() {
        let _ = unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) };
        let file = temp("a.gif");
        let (red, green) = ([0, 0, 255, 255], [0, 255, 0, 255]);
        for (disposal, left, second) in [(1, 1, [red, green]), (2, 1, [[0; 4], green]), (1, 9, [red, red])] {
            std::fs::write(&file, gif(disposal, left)).unwrap();
            let mut g = Gif::new(&file).unwrap();
            for _ in 0..2 {
                assert_eq!(g.proximo().unwrap(), Duration::from_millis(50));
                assert_eq!(g.px, [red, red].concat());
                assert_eq!(g.proximo().unwrap(), Duration::from_millis(100), "0 vale 100 ms");
                assert_eq!(g.px, second.concat(), "{disposal} {left}");
            }
            let p = Placa::new().unwrap();
            let t = p.tela_solta(8, 4).unwrap();
            g.pintar(&p, &t, (8, 4), [0.0, 0.0, 1.0, 1.0], [0.0, 0.0, 1.0, 1.0]).unwrap();
            let px = p.ler(&t).unwrap().2;
            assert_eq!(px[..3], second[0][..3]);
        }
        let _ = std::fs::remove_file(file);
    }
}
