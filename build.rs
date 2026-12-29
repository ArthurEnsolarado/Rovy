/// O ícone do .exe como .res, que o ligador aceita sem precisar do rc.exe.
fn icon() -> Option<std::path::PathBuf> {
    println!("cargo:rerun-if-changed=assets/rovy.ico");
    let ico = std::fs::read("assets/rovy.ico").ok()?;
    let out = std::path::PathBuf::from(std::env::var_os("OUT_DIR")?).join("rovy.res");
    let mut res = Vec::new();
    let mut add = |kind: u16, id: u16, flags: u16, data: &[u8]| {
        res.extend((data.len() as u32).to_le_bytes());
        res.extend(32u32.to_le_bytes());
        for v in [0xFFFF, kind, 0xFFFF, id, 0, 0, flags, 0, 0, 0, 0, 0] {
            res.extend((v as u16).to_le_bytes());
        }
        res.extend(data);
        res.resize(res.len().next_multiple_of(4), 0);
    };
    add(0, 0, 0, &[]);
    let mut group = ico[..6].to_vec();
    for (i, e) in ico[6..].chunks(16).take(ico[4] as usize).enumerate() {
        let num = |at: usize| u32::from_le_bytes([e[at], e[at + 1], e[at + 2], e[at + 3]]) as usize;
        let id = i as u16 + 1;
        add(3, id, 0x1010, &ico[num(12)..][..num(8)]);
        group.extend(&e[..12]);
        group.extend(id.to_le_bytes());
    }
    add(14, 1, 0x1030, &group);
    std::fs::write(&out, res).ok()?;
    Some(out)
}

fn main() {
    if let Some(p) = icon() {
        println!("cargo:rustc-link-arg-bins={}", p.display());
    }
    // DLLs só da System32: uma plantada ao lado do .exe não entra nem antes do main().
    println!("cargo:rustc-link-arg-bins=/DEPENDENTLOADFLAG:0x800");
    // O sinal acima vale para as nossas importações, não para as das DLLs que elas puxam
    // (d3d11 -> dxgi). Estas esperam o primeiro uso, já com `guarda::harden` valendo.
    for d in
        ["d3d11", "d2d1", "dcomp", "dwrite", "dwmapi", "dxva2", "iphlpapi", "propsys", "secur32", "powrprof", "mfplat"]
    {
        println!("cargo:rustc-link-arg-bins=/DELAYLOAD:{d}.dll");
    }
    println!("cargo:rustc-link-arg-bins=delayimp.lib");
    println!("cargo:rustc-link-arg-bins=/CETCOMPAT");
    println!("cargo:rerun-if-changed=build.rs");
}
