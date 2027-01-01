//! Outros acervos de papéis, além do Wallhaven: todos abertos, sem conta e sem chave.
//! As respostas passam pelo mesmo crivo de `papel`: só HTTPS e só dos servidores conhecidos.

use crate::papel::{Cat, From, Wall, allowed};
use crate::parse::{clean, fold, near};
use crate::services::{Http, esc};
use serde_json::Value;

/// De onde vêm as imagens. Os endereços de busca ficam nas funções abaixo.
pub const HOSTS: [&str; 5] = [
    "cdn.donmai.us",
    "upload.wikimedia.org",
    "thumb.wikimedia.org",
    "images-assets.nasa.gov",
    "openaccess-cdn.clevelandart.org",
];

/// Menor que isto fica borrado numa tela comum; em pé, não cobre a tela.
fn fits(w: u64, h: u64) -> bool {
    (1900..=20_000).contains(&w) && (1000..=20_000).contains(&h) && w * 10 >= h * 13 && w <= h * 3
}

fn wall(id: String, thumb: &str, full: &str, size: (u64, u64), about: &str) -> Option<Wall> {
    let plain = |u: &str| u.split(['?', '#']).next().unwrap_or_default().to_string();
    let (thumb, full) = (plain(thumb), plain(full));
    let image = [".jpg", ".jpeg", ".png"].iter().any(|e| full.to_ascii_lowercase().ends_with(e));
    (image && allowed(&thumb) && allowed(&full)).then(|| Wall {
        id,
        from: From::Net { thumb, full },
        size: (size.0 as u32, size.1 as u32),
        about: clean(about, 160),
    })
}

/// Um nome de arquivo nosso a partir do que o acervo usa.
fn name(source: &str, id: &str) -> String {
    let id: String =
        id.chars().map(|c| if c.is_ascii_alphanumeric() { c.to_ascii_lowercase() } else { '-' }).take(50).collect();
    format!("{source}-{id}")
}

fn danbooru(v: &Value) -> Vec<Wall> {
    let list = v.as_array().map(Vec::as_slice).unwrap_or_default();
    list.iter()
        .take(100)
        .filter_map(|d| {
            // só a nota "geral"; o site já filtra, e aqui confere de novo
            if d["rating"].as_str()? != "g" || d["is_deleted"].as_bool() == Some(true) {
                return None;
            }
            // nada gerado por IA
            if d["tag_string"].as_str()?.split(' ').any(|t| matches!(t, "ai-generated" | "ai-assisted")) {
                return None;
            }
            let size = (d["image_width"].as_u64()?, d["image_height"].as_u64()?);
            let small = d["media_asset"]["variants"].as_array()?;
            let small = small.iter().find(|x| x["type"].as_str() == Some("360x360"))?["url"].as_str()?;
            let who = d["tag_string_artist"].as_str().unwrap_or("").replace('_', " ");
            let what =
                d["tag_string_copyright"].as_str().unwrap_or("").split(' ').next().unwrap_or("").replace('_', " ");
            let about = [what, who].into_iter().filter(|s| !s.is_empty()).collect::<Vec<_>>().join(", ");
            let id = name("danbooru", &d["id"].as_u64()?.to_string());
            fits(size.0, size.1).then(|| wall(id, small, d["file_url"].as_str()?, size, &about)).flatten()
        })
        .collect()
}

fn commons(v: &Value) -> Vec<Wall> {
    let Some(pages) = v["query"]["pages"].as_object() else { return vec![] };
    let mut all: Vec<_> = pages.values().take(60).collect();
    all.sort_by_key(|p| p["index"].as_u64().unwrap_or(u64::MAX));
    all.into_iter()
        .filter_map(|p| {
            let i = p["imageinfo"].get(0)?;
            let size = (i["width"].as_u64()?, i["height"].as_u64()?);
            let title = p["title"].as_str()?.trim_start_matches("File:");
            let title = title.rsplit_once('.').map_or(title, |t| t.0);
            let id = name("commons", &p["pageid"].as_u64()?.to_string());
            fits(size.0, size.1).then(|| wall(id, i["thumburl"].as_str()?, i["url"].as_str()?, size, title)).flatten()
        })
        .collect()
}

fn nasa(v: &Value) -> Vec<Wall> {
    let list = v["collection"]["items"].as_array().map(Vec::as_slice).unwrap_or_default();
    list.iter()
        .take(60)
        .filter_map(|d| {
            let (about, links) = (d["data"].get(0)?, d["links"].as_array()?);
            let of = |rel: &str| links.iter().find(|l| l["rel"].as_str() == Some(rel));
            let big = of("canonical")?;
            let size = (big["width"].as_u64()?, big["height"].as_u64()?);
            let id = name("nasa", about["nasa_id"].as_str()?);
            let title = format!("{}, NASA", about["title"].as_str().unwrap_or(""));
            let small = of("preview")?["href"].as_str()?;
            fits(size.0, size.1).then(|| wall(id, small, big["href"].as_str()?, size, &title)).flatten()
        })
        .collect()
}

fn museum(v: &Value) -> Vec<Wall> {
    let list = v["data"].as_array().map(Vec::as_slice).unwrap_or_default();
    list.iter()
        .take(60)
        .filter_map(|d| {
            let (big, small) = (&d["images"]["print"], &d["images"]["web"]);
            let num = |k: &str| big[k].as_u64().or_else(|| big[k].as_str()?.parse().ok());
            let size = (num("width")?, num("height")?);
            let who = d["creators"].get(0).and_then(|c| c["name"].as_str()).unwrap_or("");
            let about = [d["title"].as_str().unwrap_or(""), who];
            let about = about.into_iter().filter(|s| !s.is_empty()).collect::<Vec<_>>().join(", ");
            let id = name("museu", &d["id"].as_u64()?.to_string());
            fits(size.0, size.1).then(|| wall(id, small["url"].as_str()?, big["url"].as_str()?, size, &about)).flatten()
        })
        .collect()
}

fn ask_danbooru(h: &Http, tags: &str, page: u32) -> Option<Vec<Wall>> {
    let u = format!("https://safebooru.donmai.us/posts.json?limit=40&page={page}&tags={}", esc(tags));
    Some(danbooru(&h.json(&u)?))
}

fn ask_commons(h: &Http, q: &str, page: u32) -> Option<Vec<Wall>> {
    // "imagens de qualidade": revisadas uma a uma por quem cuida do acervo
    let q = esc(&format!("{q} incategory:\"Quality images\" -\"AI-generated\" filew:>2500 filemime:jpeg"));
    let from = (page - 1) * 24;
    let u = format!(
        "https://commons.wikimedia.org/w/api.php?action=query&format=json&generator=search&gsrnamespace=6&gsrlimit=24\
         &gsroffset={from}&gsrsearch={q}&prop=imageinfo&iiprop=url%7Csize&iiurlwidth=320"
    );
    let v = h.json(&u)?;
    // "busca ocupada" acontece: uma segunda chance
    if v["error"].is_object() {
        std::thread::sleep(std::time::Duration::from_millis(900));
        return Some(commons(&h.json(&u)?));
    }
    Some(commons(&v))
}

fn ask_nasa(h: &Http, q: &str, page: u32) -> Option<Vec<Wall>> {
    let u = format!("https://images-api.nasa.gov/search?media_type=image&page_size=40&page={page}&q={}", esc(q));
    Some(nasa(&h.json(&u)?))
}

fn ask_museum(h: &Http, q: &str, page: u32) -> Option<Vec<Wall>> {
    let skip = (page - 1) * 40;
    let u = format!(
        "https://openaccess-api.clevelandart.org/api/artworks/?cc0=1&has_image=1&type=Painting&limit=40&skip={skip}\
         &fields=id,title,images,creators&q={}",
        esc(q)
    );
    Some(museum(&h.json(&u)?))
}

/// O que os outros acervos têm desta categoria. Calado quando falham: o Wallhaven já responde.
pub fn by_cat(h: &Http, c: Cat, page: u32) -> Vec<Wall> {
    let pick = |all: &[&'static str]| all[(page as usize - 1) % all.len()];
    let round = |all: &[&'static str]| (page - 1) / all.len() as u32 + 1;
    let got = match c {
        Cat::Anime => ask_danbooru(h, "scenery order:score", page),
        Cat::Natureza => {
            let q = ["mountain lake", "forest", "waterfall", "coast sunset"];
            ask_commons(h, pick(&q), round(&q))
        }
        Cat::Cidade => {
            let q = ["skyline night", "street night", "bridge night", "old town"];
            ask_commons(h, pick(&q), round(&q))
        }
        Cat::Espaco => {
            let q = ["nebula", "galaxy hubble", "earth from space", "webb telescope"];
            ask_nasa(h, pick(&q), round(&q))
        }
        Cat::Pinturas => {
            let q = ["landscape", "river", "sea", "garden"];
            return [0, 1]
                .iter()
                .filter_map(|i| ask_museum(h, q[*i * 2 + (page as usize % 2)], page.div_ceil(2)))
                .flatten()
                .collect();
        }
        _ => None,
    };
    got.unwrap_or_default()
}

/// A mesma busca nos outros acervos.
pub fn by_word(h: &Http, q: &str, page: u32) -> Vec<Wall> {
    let tag = q.trim().to_lowercase().replace(' ', "_");
    std::thread::scope(|s| {
        let a = s.spawn(|| ask_danbooru(h, &format!("{tag} order:score"), page));
        let b = s.spawn(|| ask_commons(h, q, page));
        let of = |t: std::thread::ScopedJoinHandle<Option<Vec<Wall>>>| t.join().ok().flatten().unwrap_or_default();
        weave(vec![of(a), of(b)])
    })
}

/// Um de cada lista por vez: a primeira tela já mostra de tudo.
pub fn weave(lists: Vec<Vec<Wall>>) -> Vec<Wall> {
    let most = lists.iter().map(Vec::len).max().unwrap_or(0);
    let mut out: Vec<Wall> = Vec::new();
    for i in 0..most {
        for w in lists.iter().filter_map(|l| l.get(i)) {
            if !out.iter().any(|o| o.id == w.id) {
                out.push(w.clone());
            }
        }
    }
    out
}

/// O que muita gente procura. Serve para corrigir a digitação.
const KNOWN: &str = "abstract anime aquarium arcane architecture art astronaut attack_on_titan aurora autumn azur_lane \
batman beach bears berserk bird black blade_runner bleach blue blue_archive bmw bocchi_the_rock bridge bubbles butterfly \
castle cat cats chainsaw_man cherry_blossom city cityscape clouds cookie_run counter_strike cozy cyberpunk dark \
dark_souls death_note demon_slayer desert digital_art dog doom dragon dragon_ball earth elden_ring evangelion fallout \
fantasy ferrari field final_fantasy fire fish flowers forest formula_1 fox frieren frutiger_aero galaxy garden geometry \
genshin_impact ghibli god_of_war gothic gradient green grass hatsune_miku hollow_knight honkai_star_rail horror house \
hunter_x_hunter ice island japan jujutsu_kaisen knight lake lamborghini landscape league_of_legends library lighthouse \
lofi lofi_girl luffy macro marvel matrix mclaren mecha minecraft minimalism minimalist mitsubishi monochrome moon \
mountain mountains mushroom naruto nature nebula neon night nier_automata nissan ocean one_piece one_punch_man orange \
overwatch painting paris persona persona_5 pink pixel_art planet pokemon porsche purple rain red red_dead_redemption \
retro river roblox robot rocket samurai sea sekiro sky skyline snow solo_leveling sonic space spider_man spirited_away \
spring star_wars stars steampunk steins_gate street summer sun sunset supercar sword sword_art_online tiger tokyo \
tokyo_ghoul totoro touhou train tree trees triangles undertale universe valley valorant vaporwave violet_evergarden \
volcano warhammer waterfall watercolor waves white windows winter witcher wolf wuthering_waves xenoverse yellow zelda \
zenless_zone_zero";

/// Português e espanhol para as palavras que os acervos entendem.
const WORDS: &str = "abismo=abyss agua=water alvorada=dawn amanecer=sunrise amanhecer=sunrise amarelo=yellow \
amarillo=yellow animais=animals animales=animals aquarela=watercolor arbol=tree arco-iris=rainbow arvore=tree arvores=trees \
atardecer=sunset aviao=airplane avion=airplane azul=blue barco=boat blanco=white bosque=forest branco=white \
cachoeira=waterfall cachorro=dog calle=street caminho=path camino=path campo=field carro=car carros=cars cascada=waterfall \
castelo=castle castillo=castle cavaleiro=knight ceu=sky chuva=rain cidade=city cielo=sky ciudad=city coche=car \
coches=cars coelho=rabbit colina=hill cor=color cores=colors deserto=desert desierto=desert dragao=dragon espacio=space \
espaco=space espada=sword estrada=road estrela=star estrelas=stars estrella=star estrellas=stars farol=lighthouse \
flor=flower flores=flowers floresta=forest fogo=fire foguete=rocket folhas=leaves fuego=fire futurista=futuristic \
gato=cat gatos=cats gelo=ice hielo=ice ilha=island inverno=winter invierno=winter isla=island japao=japan jardim=garden \
jardin=garden jogo=game jogos=games juego=game juegos=games lago=lake laranja=orange lluvia=rain lobo=wolf lua=moon \
luna=moon luz=light luzes=lights mar=sea menina=girl minimalista=minimalist montana=mountain montanha=mountain \
montanhas=mountains morado=purple moto=motorcycle nave=spaceship navio=ship negro=black neve=snow nieve=snow noche=night \
noite=night nubes=clouds nuvem=cloud nuvens=clouds oceano=ocean onda=wave ondas=waves otono=autumn outono=autumn \
paisagem=landscape paisaje=landscape pajaro=bird passaro=bird peixe=fish perro=dog pez=fish planeta=planet playa=beach \
ponte=bridge pordosol=sunset praia=beach predio=building preto=black primavera=spring puente=bridge raposa=fox rio=river \
robo=robot rojo=red rosa=pink rosado=pink rua=street roxo=purple sol=sun sombrio=dark tigre=tiger tren=train trem=train \
universo=universe urso=bear verano=summer verao=summer verde=green vermelho=red viento=wind vento=wind volcan=volcano \
vulcao=volcano zorro=fox";

/// A busca como os acervos a entendem: palavra em português ou espanhol vira inglês.
pub fn english(q: &str) -> String {
    let low = fold(q.trim());
    let of = |w: &str| WORDS.split_whitespace().filter_map(|p| p.split_once('=')).find(|p| p.0 == w).map(|p| p.1);
    let skip = ["de", "do", "da", "del", "la", "el", "com", "con", "no", "na", "en", "em"];
    if low == "por do sol" || low == "puesta de sol" {
        return "sunset".into();
    }
    let words: Vec<&str> = low.split_whitespace().collect();
    if !words.iter().any(|w| of(w).is_some()) {
        return q.trim().into();
    }
    words.iter().filter(|w| !skip.contains(w)).map(|w| of(w).unwrap_or(w)).collect::<Vec<_>>().join(" ")
}

/// O termo conhecido mais perto do que foi digitado, se ele não for um.
pub fn fix(q: &str) -> Option<String> {
    let low = fold(q.trim());
    let known = || KNOWN.split_whitespace().map(|k| k.replace('_', " "));
    if low.chars().count() < 4 || known().any(|k| k == low) {
        return None;
    }
    let size = |s: &str| s.chars().count();
    // tamanho parecido: "nar" não vira "naruto" sozinho
    let close = |k: &str| size(k).abs_diff(size(&low)) <= 2;
    let best = known().filter(|k| close(k)).filter_map(|k| Some((near(&low, &k)?, k))).min();
    let other = || {
        let pairs = WORDS.split_whitespace().filter_map(|p| p.split_once('='));
        let near = pairs.filter(|p| close(p.0)).filter_map(|p| Some((near(&low, p.0)?, p.1.to_string())));
        near.min()
    };
    best.into_iter().chain(other()).min_by_key(|b| b.0).map(|b| b.1).filter(|k| *k != low)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn busca_perdoa_lingua_e_digitacao() {
        assert_eq!(english("praia"), "beach");
        assert_eq!(english("Lago de noite"), "lake night");
        assert_eq!(english("genshin impact"), "genshin impact");
        for (bad, good) in [("narutto", "naruto"), ("genshin inpact", "genshin impact"), ("montahna", "mountain")] {
            assert_eq!(fix(bad).as_deref(), Some(good));
        }
        assert_eq!(fix("naruto"), None);
        assert_eq!(fix("qwzxkj"), None);
    }

    #[test]
    fn acervo_hostil_nao_entra() {
        let v = serde_json::json!([
            {"id": 1, "rating": "q", "tag_string": "a", "image_width": 3000, "image_height": 1700, "file_url": "https://cdn.donmai.us/original/a.jpg",
             "media_asset": {"variants": [{"type": "360x360", "url": "https://cdn.donmai.us/a.jpg"}]}},
            {"id": 2, "rating": "g", "tag_string": "a", "image_width": 3000, "image_height": 1700, "file_url": "https://outro.example/a.jpg",
             "media_asset": {"variants": [{"type": "360x360", "url": "https://cdn.donmai.us/a.jpg"}]}},
            {"id": 4, "rating": "g", "tag_string": "scenery ai-generated sky", "image_width": 3000, "image_height": 1700,
             "file_url": "https://cdn.donmai.us/original/a.jpg",
             "media_asset": {"variants": [{"type": "360x360", "url": "https://cdn.donmai.us/a.jpg"}]}},
            {"id": 3, "rating": "g", "tag_string": "scenery sky", "image_width": 3000, "image_height": 1700, "file_url": "https://cdn.donmai.us/original/a.jpg",
             "media_asset": {"variants": [{"type": "360x360", "url": "https://cdn.donmai.us/a.jpg"}]}}
        ]);
        let got = danbooru(&v);
        assert_eq!(got.len(), 1, "só a nota geral, só dos servidores conhecidos e nada de IA");
        assert_eq!(got[0].id, "danbooru-3");
        for t in ["null", "[]", "{}", r#"{"query":{"pages":{"1":{"imageinfo":[]}}}}"#, r#"{"data":[{"images":null}]}"#]
        {
            let v: Value = serde_json::from_str(t).unwrap();
            assert!(danbooru(&v).len() + commons(&v).len() + nasa(&v).len() + museum(&v).len() == 0);
        }
    }

    #[test]
    #[ignore = "fala com os acervos de verdade"]
    fn acervos_respondem() {
        let h = Http::new();
        for c in [Cat::Anime, Cat::Natureza, Cat::Cidade, Cat::Espaco, Cat::Pinturas] {
            let t = std::time::Instant::now();
            let v = by_cat(&h, c, 1);
            println!("{c:?}: {} em {:?}; {:?}", v.len(), t.elapsed(), v.first());
            // o Commons recusa buscas quando está cheio, e a galeria vive sem ele
            assert!(!v.is_empty() || matches!(c, Cat::Natureza | Cat::Cidade), "{c:?}");
        }
        println!("busca: {}", by_word(&h, "hatsune miku", 1).len());
    }
}
