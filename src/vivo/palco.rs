//! Onde o papel animado aparece: a placa de vídeo e uma janela por monitor, atrás dos ícones.

use super::Encaixe;
use crate::gfx::Img;
use crate::papel;
use std::cell::OnceCell;
use windows::Win32::Foundation::*;
use windows::Win32::Graphics::Direct2D::*;
use windows::Win32::Graphics::Direct3D::*;
use windows::Win32::Graphics::Direct3D11::*;
use windows::Win32::Graphics::DirectComposition::*;
use windows::Win32::Graphics::Dxgi::Common::*;
use windows::Win32::Graphics::Dxgi::*;
use windows::Win32::Graphics::Gdi::ScreenToClient;
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::WindowsAndMessaging::*;
use windows::core::*;
use windows_numerics::Matrix3x2;

pub struct Placa {
    pub dev: ID3D11Device,
    pub ctx: ID3D11DeviceContext,
    pub dxgi: IDXGIDevice,
    dcomp: IDCompositionDevice,
    d2d: OnceCell<ID2D1DeviceContext>,
}

impl Placa {
    pub fn new() -> Result<Placa> {
        unsafe {
            let forced = std::env::var("ROVY_PLACA").is_ok_and(|v| v == "programa");
            let (mut dev, mut ctx) = (None, None);
            // com decodificação na placa; sem ela, na placa mesmo assim; sem placa, no processador
            let ways = [
                (D3D_DRIVER_TYPE_HARDWARE, D3D11_CREATE_DEVICE_BGRA_SUPPORT | D3D11_CREATE_DEVICE_VIDEO_SUPPORT),
                (D3D_DRIVER_TYPE_HARDWARE, D3D11_CREATE_DEVICE_BGRA_SUPPORT),
                (D3D_DRIVER_TYPE_WARP, D3D11_CREATE_DEVICE_BGRA_SUPPORT),
            ];
            for (kind, flags) in ways.into_iter().skip(if forced { 2 } else { 0 }) {
                let r = D3D11CreateDevice(
                    None,
                    kind,
                    HMODULE::default(),
                    flags,
                    None,
                    D3D11_SDK_VERSION,
                    Some(&mut dev),
                    None,
                    Some(&mut ctx),
                );
                if r.is_ok() {
                    break;
                }
            }
            let dev: ID3D11Device = dev.ok_or(E_FAIL)?;
            // o Media Foundation usa a placa de outras threads
            let _ = dev.cast::<ID3D11Multithread>()?.SetMultithreadProtected(true);
            let dxgi: IDXGIDevice = dev.cast()?;
            // na fila da placa, qualquer jogo passa na frente
            let _ = dxgi.SetGPUThreadPriority(-4);
            Ok(Placa {
                dcomp: DCompositionCreateDevice(&dxgi)?,
                ctx: ctx.ok_or(E_FAIL)?,
                dxgi,
                dev,
                d2d: OnceCell::new(),
            })
        }
    }

    pub fn d2d(&self) -> Result<&ID2D1DeviceContext> {
        if self.d2d.get().is_none() {
            let dc =
                unsafe { D2D1CreateDevice(&self.dxgi, None)?.CreateDeviceContext(D2D1_DEVICE_CONTEXT_OPTIONS_NONE)? };
            let _ = self.d2d.set(dc);
        }
        self.d2d.get().ok_or(E_FAIL.into())
    }

    /// Uma superfície comum, para olhar um quadro sem janela nenhuma.
    pub fn tela_solta(&self, w: u32, h: u32) -> Result<ID3D11Texture2D> {
        let d = D3D11_TEXTURE2D_DESC {
            Width: w,
            Height: h,
            MipLevels: 1,
            ArraySize: 1,
            Format: DXGI_FORMAT_B8G8R8A8_UNORM,
            SampleDesc: DXGI_SAMPLE_DESC { Count: 1, Quality: 0 },
            Usage: D3D11_USAGE_DEFAULT,
            BindFlags: (D3D11_BIND_RENDER_TARGET.0 | D3D11_BIND_SHADER_RESOURCE.0) as u32,
            ..Default::default()
        };
        let mut t = None;
        unsafe { self.dev.CreateTexture2D(&d, None, Some(&mut t))? };
        t.ok_or(E_FAIL.into())
    }

    /// Os pixels de uma superfície, em BGRA e opacos.
    pub fn ler(&self, t: &ID3D11Texture2D) -> Result<(u32, u32, Vec<u8>)> {
        unsafe {
            let mut d = D3D11_TEXTURE2D_DESC::default();
            t.GetDesc(&mut d);
            (d.Usage, d.BindFlags, d.MiscFlags) = (D3D11_USAGE_STAGING, 0, 0);
            d.CPUAccessFlags = D3D11_CPU_ACCESS_READ.0 as u32;
            let mut copy = None;
            self.dev.CreateTexture2D(&d, None, Some(&mut copy))?;
            let copy: ID3D11Texture2D = copy.ok_or(E_FAIL)?;
            self.ctx.CopyResource(&copy, t);
            let mut m = D3D11_MAPPED_SUBRESOURCE::default();
            self.ctx.Map(&copy, 0, D3D11_MAP_READ, 0, Some(&mut m))?;
            let row = d.Width as usize * 4;
            let mut px = Vec::with_capacity(row * d.Height as usize);
            for y in 0..d.Height as usize {
                let p = (m.pData as *const u8).add(y * m.RowPitch as usize);
                px.extend_from_slice(std::slice::from_raw_parts(p, row));
            }
            self.ctx.Unmap(&copy, 0);
            px.chunks_exact_mut(4).for_each(|c| c[3] = 255);
            Ok((d.Width, d.Height, px))
        }
    }

    pub fn limpar(&self, t: &ID3D11Texture2D) -> Result<()> {
        unsafe {
            let mut v = None;
            self.dev.CreateRenderTargetView(t, None, Some(&mut v))?;
            self.ctx.ClearRenderTargetView(&v.ok_or(E_FAIL)?, &[0.0, 0.0, 0.0, 1.0]);
        }
        Ok(())
    }
}

/// O pedaço do vídeo que cai numa tela (frações dele) e onde ele entra nela (frações dela).
/// `tudo` é a área que o vídeo cobre: a própria tela ou, estendido, todas juntas.
pub fn recorte(video: (f32, f32), tela: [f32; 4], tudo: [f32; 4], e: Encaixe) -> ([f32; 4], [f32; 4]) {
    let (vw, vh) = (video.0.max(1.0), video.1.max(1.0));
    let (w, h) = ((tudo[2] - tudo[0]).max(1.0), (tudo[3] - tudo[1]).max(1.0));
    let (kx, ky) = match e {
        Encaixe::Esticar => (w / vw, h / vh),
        Encaixe::Encher => ((w / vw).max(h / vh), (w / vw).max(h / vh)),
        Encaixe::Inteiro => ((w / vw).min(h / vh), (w / vw).min(h / vh)),
    };
    let (pw, ph) = (vw * kx, vh * ky);
    let (x, y) = (tudo[0] + (w - pw) / 2.0, tudo[1] + (h - ph) / 2.0);
    let see = [x.max(tela[0]), y.max(tela[1]), (x + pw).min(tela[2]), (y + ph).min(tela[3])];
    if see[2] <= see[0] || see[3] <= see[1] {
        return ([0.0; 4], [0.0; 4]); // esta tela só tem faixa preta
    }
    let (tw, th) = ((tela[2] - tela[0]).max(1.0), (tela[3] - tela[1]).max(1.0));
    let src = [(see[0] - x) / pw, (see[1] - y) / ph, (see[2] - x) / pw, (see[3] - y) / ph];
    let dst = [(see[0] - tela[0]) / tw, (see[1] - tela[1]) / th, (see[2] - tela[0]) / tw, (see[3] - tela[1]) / th];
    (src.map(|v| v.clamp(0.0, 1.0)), dst.map(|v| v.clamp(0.0, 1.0)))
}

unsafe extern "system" fn quieta(h: HWND, m: u32, w: WPARAM, l: LPARAM) -> LRESULT {
    unsafe { DefWindowProcW(h, m, w, l) }
}

const CLASSE: PCWSTR = w!("RovyVivo");

/// Só para testes: janelas soltas e fora da tela, sem tocar na área de trabalho de ninguém.
pub fn longe() -> bool {
    cfg!(debug_assertions) && std::env::var_os("ROVY_LONGE").is_some()
}

/// A janela de um monitor.
pub struct Tela {
    pub hwnd: HWND,
    pub rc: [i32; 4],
    _alvo: IDCompositionTarget,
    raiz: IDCompositionVisual,
    /// Onde entra o vídeo ou a página; a escala é daqui.
    pub dentro: IDCompositionVisual,
    fx: IDCompositionEffectGroup,
    /// Imagem parada por cima: o último quadro, enquanto a página dorme ou ainda abre.
    capa: IDCompositionVisual,
    fx_capa: IDCompositionEffectGroup,
    sc: Option<(IDXGISwapChain1, (u32, u32))>,
}

impl Tela {
    pub fn new(p: &Placa, rc: [i32; 4]) -> Result<Tela> {
        unsafe {
            let (pai, icones) = papel::host().ok_or(E_FAIL)?;
            let inst = GetModuleHandleW(None)?;
            let class = WNDCLASSW {
                lpfnWndProc: Some(quieta),
                hInstance: inst.into(),
                lpszClassName: CLASSE,
                ..Default::default()
            };
            RegisterClassW(&class);
            let ex = WS_EX_NOREDIRECTIONBITMAP | WS_EX_NOACTIVATE | WS_EX_TOOLWINDOW | WS_EX_TRANSPARENT;
            let (w, h) = (rc[2] - rc[0], rc[3] - rc[1]);
            let hwnd =
                CreateWindowExW(ex, CLASSE, None, WS_POPUP, rc[0], rc[1], w, h, None, None, Some(inst.into()), None)?;
            let make = || -> Result<Tela> {
                let alvo = p.dcomp.CreateTargetForHwnd(hwnd, true)?;
                let (raiz, dentro) = (p.dcomp.CreateVisual()?, p.dcomp.CreateVisual()?);
                raiz.AddVisual(&dentro, true, None)?;
                let (capa, fx_capa) = (p.dcomp.CreateVisual()?, p.dcomp.CreateEffectGroup()?);
                raiz.AddVisual(&capa, true, &dentro)?;
                alvo.SetRoot(&raiz)?;
                let fx = p.dcomp.CreateEffectGroup()?;
                if !longe() {
                    SetWindowLongPtrW(hwnd, GWL_STYLE, WS_CHILD.0 as isize);
                    SetParent(hwnd, Some(pai))?;
                    let mut at = POINT { x: rc[0], y: rc[1] };
                    let _ = ScreenToClient(pai, &mut at);
                    SetWindowPos(hwnd, Some(icones.unwrap_or(HWND_TOP)), at.x, at.y, w, h, SWP_NOACTIVATE)?;
                }
                let t = Tela { hwnd, rc, _alvo: alvo, raiz, dentro, fx, capa, fx_capa, sc: None };
                t.brilho(p, 0.0);
                let _ = ShowWindow(hwnd, SW_SHOWNOACTIVATE);
                Ok(t)
            };
            make().inspect_err(|_| _ = DestroyWindow(hwnd))
        }
    }

    pub fn tamanho(&self) -> (u32, u32) {
        ((self.rc[2] - self.rc[0]).max(1) as u32, (self.rc[3] - self.rc[1]).max(1) as u32)
    }

    /// Opacidade; quem mistura é o Windows.
    pub fn brilho(&self, p: &Placa, a: f32) {
        unsafe {
            let _ = self.fx.SetOpacity2(a.clamp(0.0, 1.0));
            let none = None::<&IDCompositionEffect>;
            let _ = if a < 1.0 { self.raiz.SetEffect(&self.fx) } else { self.raiz.SetEffect(none) };
            let _ = p.dcomp.Commit();
        }
    }

    /// Põe uma imagem por cima, esticada até a tela.
    pub fn cobrir(&self, p: &Placa, i: &Img) -> Result<()> {
        unsafe {
            let d = DXGI_SWAP_CHAIN_DESC1 {
                Width: i.w,
                Height: i.h,
                Format: DXGI_FORMAT_B8G8R8A8_UNORM,
                SampleDesc: DXGI_SAMPLE_DESC { Count: 1, Quality: 0 },
                BufferUsage: DXGI_USAGE_RENDER_TARGET_OUTPUT,
                BufferCount: 2,
                SwapEffect: DXGI_SWAP_EFFECT_FLIP_DISCARD,
                AlphaMode: DXGI_ALPHA_MODE_IGNORE,
                ..Default::default()
            };
            let fac: IDXGIFactory2 = p.dxgi.GetAdapter()?.GetParent()?;
            let sc = fac.CreateSwapChainForComposition(&p.dxgi, &d, None)?;
            let t: ID3D11Texture2D = sc.GetBuffer(0)?;
            p.ctx.UpdateSubresource(&t, 0, None, i.px.as_ptr().cast(), i.w * 4, 0);
            sc.Present(0, DXGI_PRESENT(0)).ok()?;
            let (w, h) = self.tamanho();
            let (x, y) = (w as f32 / i.w as f32, h as f32 / i.h as f32);
            self.capa.SetTransform2(&Matrix3x2 { M11: x, M12: 0.0, M21: 0.0, M22: y, M31: 0.0, M32: 0.0 })?;
            self.capa.SetContent(&sc)?;
            self.luz_da_capa(p, 1.0);
            Ok(())
        }
    }

    pub fn luz_da_capa(&self, p: &Placa, a: f32) {
        unsafe {
            let _ = self.fx_capa.SetOpacity2(a.clamp(0.0, 1.0));
            let none = None::<&IDCompositionEffect>;
            let _ = if a < 1.0 { self.capa.SetEffect(&self.fx_capa) } else { self.capa.SetEffect(none) };
            if a <= 0.0 {
                let _ = self.capa.SetContent(None); // e a memória dela volta
            }
            let _ = p.dcomp.Commit();
        }
    }

    /// O conteúdo é desenhado menor e o Windows o estica até a tela.
    pub fn escala(&self, p: &Placa, x: f32, y: f32) {
        unsafe {
            let m = Matrix3x2 { M11: x, M12: 0.0, M21: 0.0, M22: y, M31: 0.0, M32: 0.0 };
            let _ = self.dentro.SetTransform2(&m);
            let _ = p.dcomp.Commit();
        }
    }

    /// Desenha um quadro de `size` pixels.
    pub fn quadro(
        &mut self,
        p: &Placa,
        size: (u32, u32),
        f: impl FnOnce(&ID3D11Texture2D) -> Result<bool>,
    ) -> Result<bool> {
        unsafe {
            if self.sc.as_ref().is_none_or(|s| s.1 != size) {
                let d = DXGI_SWAP_CHAIN_DESC1 {
                    Width: size.0,
                    Height: size.1,
                    Format: DXGI_FORMAT_B8G8R8A8_UNORM,
                    SampleDesc: DXGI_SAMPLE_DESC { Count: 1, Quality: 0 },
                    BufferUsage: DXGI_USAGE_RENDER_TARGET_OUTPUT,
                    BufferCount: 2,
                    SwapEffect: DXGI_SWAP_EFFECT_FLIP_DISCARD,
                    AlphaMode: DXGI_ALPHA_MODE_IGNORE,
                    ..Default::default()
                };
                let fac: IDXGIFactory2 = p.dxgi.GetAdapter()?.GetParent()?;
                let sc = fac.CreateSwapChainForComposition(&p.dxgi, &d, None)?;
                self.dentro.SetContent(&sc)?;
                self.sc = Some((sc, size));
                let (w, h) = self.tamanho();
                self.escala(p, w as f32 / size.0 as f32, h as f32 / size.1 as f32);
            }
            let Some((sc, _)) = &self.sc else { return Ok(false) };
            if !f(&sc.GetBuffer(0)?)? {
                return Ok(false);
            }
            sc.Present(0, DXGI_PRESENT(0)).ok()?;
            Ok(true)
        }
    }

    /// O Explorer reiniciou e levou a janela junto?
    pub fn viva(&self) -> bool {
        unsafe { IsWindow(Some(self.hwnd)) }.as_bool()
    }

    /// Ao trocar o papel parado, o Explorer põe a janela dele na frente: volta para trás dos ícones.
    pub fn na_frente(&self) {
        if longe() {
            return;
        }
        unsafe {
            let mut h = self.hwnd;
            while let Ok(p) = GetWindow(h, GW_HWNDPREV) {
                let mut c = [0u16; 32];
                let n = GetClassNameW(p, &mut c) as usize;
                match String::from_utf16_lossy(&c[..n]).as_str() {
                    "SHELLDLL_DefView" => return,
                    "RovyVivo" | "RovyOnda" => h = p,
                    _ => break,
                }
            }
            if let Some((_, Some(icons))) = papel::host() {
                let flags = SWP_NOACTIVATE | SWP_NOMOVE | SWP_NOSIZE;
                let _ = SetWindowPos(self.hwnd, Some(icons), 0, 0, 0, 0, flags);
            }
        }
    }
}

impl Drop for Tela {
    fn drop(&mut self) {
        unsafe {
            let _ = DestroyWindow(self.hwnd);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn encaixe_cobre_sem_deformar() {
        let tela = [0.0, 0.0, 1920.0, 1080.0];
        let near = |a: f32, b: f32| (a - b).abs() < 0.001;
        // vídeo em pé, cobrindo: usa a largura toda e corta em cima e embaixo por igual
        let (s, d) = recorte((1080.0, 1920.0), tela, tela, Encaixe::Encher);
        assert!(
            d == [0.0, 0.0, 1.0, 1.0] && near(s[0], 0.0) && near(s[2], 1.0) && near(s[1], 1.0 - s[3]) && s[1] > 0.3
        );
        // inteiro: nada é cortado, sobram faixas iguais dos lados
        let (s, d) = recorte((1080.0, 1920.0), tela, tela, Encaixe::Inteiro);
        assert!(s == [0.0, 0.0, 1.0, 1.0] && near(d[0], 1.0 - d[2]) && d[0] > 0.3 && near(d[1], 0.0));
        let (s, d) = recorte((1080.0, 1920.0), tela, tela, Encaixe::Esticar);
        assert!(s == d && s == [0.0, 0.0, 1.0, 1.0]);
    }

    #[test]
    fn estendido_continua_de_uma_tela_para_a_outra() {
        let (a, b) = ([-1920.0, 0.0, 0.0, 1080.0], [0.0, 0.0, 1920.0, 1080.0]);
        let tudo = [-1920.0, 0.0, 1920.0, 1080.0];
        let l = recorte((3840.0, 2160.0), a, tudo, Encaixe::Encher).0;
        let r = recorte((3840.0, 2160.0), b, tudo, Encaixe::Encher).0;
        assert!((l[2] - r[0]).abs() < 0.001 && l[0] < 0.001 && r[2] > 0.999 && (l[1], l[3]) == (r[1], r[3]));
        // um monitor onde o vídeo inteiro não chega fica preto, sem conta com zero
        let longe = [0.0, 5000.0, 1920.0, 6000.0];
        assert_eq!(recorte((100.0, 1.0), longe, tudo, Encaixe::Inteiro).1, [0.0; 4]);
    }
}
