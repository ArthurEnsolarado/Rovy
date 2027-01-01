# Rovy

Barra, busca e Alt+Tab novos para o Windows 11, nas cores do seu papel de parede.
Feito em Rust com Direct2D: sem conta e sem anúncio. Em português, inglês e espanhol.

[![versão](https://img.shields.io/github/v/release/ArthurEnsolarado/Rovy?style=flat&color=E8B27D&label=vers%C3%A3o)](https://github.com/ArthurEnsolarado/Rovy/releases/latest) [![downloads](https://img.shields.io/github/downloads/ArthurEnsolarado/Rovy/total?style=flat&color=E8B27D&label=downloads)](https://github.com/ArthurEnsolarado/Rovy/releases) [![licença](https://img.shields.io/github/license/ArthurEnsolarado/Rovy?style=flat&color=E8B27D&label=licen%C3%A7a)](LICENSE)

**[Baixar para Windows](https://github.com/ArthurEnsolarado/Rovy/releases/latest)** · [Guia com imagens](docs/GUIA.md) · [Read in English](README.md)

![O mostrador aberto](docs/mostrador.png)

| Busca | Papéis de parede |
|---|---|
| ![Busca](docs/busca.png) | ![Papéis de parede](docs/papeis.png) |

As imagens são desenhadas pelo próprio programa, com dados de exemplo. As pinturas são de domínio público, do Museu de Arte de Cleveland.

## Usar

Primeira vez? O [guia](docs/GUIA.md) mostra como instalar, ajustar, atualizar e remover, passo a passo.

Feito para o Windows 11. No Windows 10 os ícones e as fontes já se adaptam, mas o resto ainda não foi testado lá. Baixe o zip em [Releases](https://github.com/ArthurEnsolarado/Rovy/releases), extraia e abra o
`rovy.exe`. Ele não tem assinatura digital, então o Windows pode avisar que não o reconhece. O Rovy guarda uma cópia dele em `%LOCALAPPDATA%\Programs\Rovy` e
sempre inicia dali, então dá para apagar o que foi baixado; abrir uma versão mais nova atualiza essa cópia. Para remover,
desligue **Abrir junto com o Windows**, feche o Rovy e apague essa pasta. Para sair, use **Fechar Rovy** nas
configurações: a barra do Windows volta. YouTube e sites como papel de parede usam o WebView2, que já vem no Windows 11.

Para compilar, com o [Rust](https://rustup.rs) instalado:

```powershell
cargo build --release
.\target\release\rovy.exe
```

- **Win**: busca. Abre apps, arquivos, janelas e telas de Configurações, e entende
  `18% de 240`, `timer 10 min`, `foco 25`, `tarefa remédio 22h`, `evento dentista sex 14h`, `desligar`.
- **Vários monitores**: cada um tem a própria barra e o próprio mostrador, na escala dele. A busca e o Alt+Tab abrem onde está o mouse. Jogo em tela cheia num monitor continua sem barra, mesmo com você usando o outro. Dá para deixar a barra só no principal em Configurar.
- **Animações**: a pílula clicada cresce e vira o painel, e o painel volta para ela ao fechar. Param todas se "Efeitos de animação" estiver desligado no Windows.
- **Player** (na pílula da hora, quando há música): capa, título ou verso e um medidorzinho que segue o som dele.
  Pare o mouse nele para descer o player inteiro, com a letra acompanhando a voz; clique num verso para pular até ele. Clique nele para prender aberto; clicar fora, Esc ou outro clique fecha.
  A roda do mouse nele muda só o volume da música, sem mexer no resto do PC; a régua e o mudo ficam ao lado dos botões.
  As barras leem só o medidor de volume do Windows: nenhum áudio é gravado. A letra é opcional e vem do LRCLIB, que
  recebe título, artista e duração.
- **Spotify**: ligue a sua conta para buscar, tocar suas listas, curtir e ouvir sem o programa do Spotify aberto. O painel
  ensina: crie um app grátis em [developer.spotify.com/dashboard](https://developer.spotify.com/dashboard), ponha
  `http://127.0.0.1:8898/callback` em Redirect URIs e cole o Client ID no Rovy. Tocar precisa do **Premium**, regra deles.
  A senha é só no site do Spotify; a chave de acesso fica cifrada pelo Windows, dura 6 meses e **Sair** a apaga. Com a
  música saindo pelo Rovy a letra fica desligada, porque as regras deles não permitem as duas juntas. O Rovy não é feito
  nem aprovado pelo Spotify.
- **Alt+Tab**: as janelas por ordem de uso, com miniaturas ao vivo, também das janelas minimizadas quando o Windows tem a imagem. Continue segurando o Alt e digite para filtrar; Delete ou o × fecha a janela. O mouse também escolhe, mas o teclado tem prioridade.
- **Mostrador** (no meio): hora, calendário, letra da música, timer, volume, códigos de login, próximo compromisso.
  Pare o mouse nele para abrir, com relógio de ponteiros e os compromissos das próximas 12 horas na beirada. Solte arquivos nele para guardá-los à mão e arraste de volta quando precisar.
- **Tarefas e lembretes**: escreva a hora junto ("ligar pra Ana em 20 min", "conta amanhã"). Na hora, o mostrador avisa;
  dá para adiar, tirar a hora ou começar um foco de 25 min com o nome da tarefa. O Rovy precisa estar aberto.
- **Bandeja**: os ícones dos programas, também os que já estavam abertos, com clique, clique duplo e o menu do clique direito. Ela fica aberta junto com o menu.
- **Prévia**: pare o mouse num app para ver as janelas dele ao vivo. Nos outros itens aparece o nome; se preferir ele no
  meio da barra, ligue "Nome no centro" em Configurar.
- **Sistema** (clique em CPU, RAM ou rede): processador, memória, placa de vídeo e disco pelo nome, com uso, velocidade, temperatura da placa e o que cada número mede. A lista de programas ordena por CPU, RAM ou Vídeo; clique num programa para mostrar a janela, abrir a pasta ou encerrar.
  Se algo congelar por mais de 0,7 s, o painel diz se foi o PC inteiro ou só o Rovy, e quem mais pesava. O histórico fica só neste PC, em `travadas.txt`, na pasta de dados do Rovy.
- **Barra cheia**: os instrumentos que não cabem ficam em `+N`. O canto direito da tela mostra a área de trabalho.
- **Fixados**: na primeira vez a barra começa com os do Windows. Para mudar, clique direito num app da barra ou da busca.
- **Barra**: clique direito num app mostra as janelas dele e fixa; clique do meio abre outra janela;
  a roda do mouse muda o volume; clique direito no vazio abre os atalhos e o **Configurar o Rovy**.

Com um programa aberto como administrador na frente, o Windows não entrega o teclado a apps comuns:
a tecla Win e o Alt+Tab voltam a ser os do Windows, e a busca pede um clique antes de digitar.

Em tela cheia (jogos, vídeo) a barra some. A tecla Win traz ela de volta junto com a busca.

## Temas e papéis de parede

Clique direito no vazio da barra, **Configurar o Rovy**, **Aparência**. São dezesseis: Aero Glass e Frutiger Aero, com as 16 cores de vidro do Windows 7,
Liquid Glass, Dark Glass, Luna, Clássico, Moderno escuro e claro, Preto puro, Instrumento, Terminal, Neon, Nórdico, Sakura,
Café e Papel.

O ícone de quadro na barra (ou **Papéis de parede**, no painel de Controles) abre a galeria: sugestões que combinam com o tema, anime, natureza, espaço, cidade,
jogos, carros, minimalista, arte digital e a foto do dia do Bing. A busca procura no
Wallhaven, no Danbooru, no Wikimedia Commons, na NASA e no Museu de Arte de Cleveland (só conteúdo livre) e baixa o arquivo original. O que os acervos
marcam como feito por IA fica de fora, e um errinho de digitação não atrapalha. A troca entra em onda, atrás dos
ícones. As telas em miniatura no alto
mostram o que está em cada monitor: clique numa para trocar só ela, ou use **Todas as telas** ou **Estender**.
O que você usou fica em **Baixados**, de onde dá para reaplicar ou mandar para a Lixeira.
**Voltar ao meu** devolve o papel que você tinha antes. Pela busca também dá: `papel totoro`, `tema luna`.

### Animados

Na aba **Animados**, escolha um vídeo ou GIF do PC ou cole um link: YouTube (vídeo, lista ou canal), X ou uma página
qualquer. Se a página tiver um arquivo de vídeo, o Rovy baixa a maior versão que achar (até 400 MB) e toca do PC. Se não
der para baixar, abre a página e mostra só o vídeo. Sem vídeo, a página inteira vira o papel.

Som, velocidade, quadros por segundo, qualidade e encaixe se ajustam ali mesmo. Quando ninguém vê o papel, ou com um jogo
em tela cheia, ele para. Alguns sites bloqueiam programas e não abrem.

## Se algo der errado

A barra do Windows volta sozinha quando o Rovy fecha, mesmo se ele travar: um segundo processo
`rovy` cuida disso. Se ainda assim ela não voltar:

```powershell
.\target\release\rovy.exe --restore
```

## O que sai do PC

Nada, até você ligar:

| Recurso | Vai para | O que vai |
|---|---|---|
| Clima | open-meteo.com | nome da cidade ou o centro dela |
| Letra da música | lrclib.net | título, artista e duração |
| Spotify | spotify.com, scdn.co | o que você buscar, tocar e curtir, com a sua conta |
| Moedas | coingecko.com | quais moedas |
| GitHub | api.github.com | seu usuário |
| Galeria de papéis | wallhaven.cc, donmai.us, wikimedia.org, nasa.gov, clevelandart.org, bing.com | o que você procurar, só com a galeria aberta |
| Animados do YouTube | YouTube | o vídeo pedido, como numa aba do navegador |
| Animados do X | vxtwitter.com, fxtwitter.com, video.twimg.com | o número do post |
| Outros links animados | o site do link e o servidor de vídeo dele | o pedido da página e do vídeo |
| Agenda | o endereço ICS que você colar | só o pedido de leitura |

**Usar a cidade mais próxima** (no painel do clima) pergunta a posição ao Windows só quando você clica, compara com uma
lista de cidades que vem no programa e esquece. O Rovy não grava nem envia coordenadas suas. Para saber a posição,
o próprio Windows pode consultar a Microsoft; quem não quiser isso escreve o nome da cidade.

## Widget próprio

Em `%APPDATA%\Rovy\config.toml`:

```toml
[[personalizados]]
nome = "Espaço"
comando = "echo ola"   # a primeira linha que o comando escrever aparece na barra
segundos = 60
```

Depois marque-o em Configurar, em "Instrumentos na barra". Ele só roda depois que você clicar nele, ler o comando e
permitir. Mudou o comando, pede de novo.

## Segurança

- Downloads só por HTTPS e com limite de tamanho. Os da galeria, só dos servidores conhecidos; os de um link que você colar,
  do servidor que a página indicar, nunca de um endereço da rede de casa. O nome do arquivo é montado aqui e o tipo
  é conferido pelo conteúdo.
- DLLs só da System32: uma DLL falsa ao lado do .exe é ignorada.
- Mensagens forjadas por outros programas não fecham, não travam e não escondem a barra.
- Códigos de login copiados ficam fora do histórico (Win+V) e da nuvem.
- Endereços de agenda ficam em texto comum no `config.toml`. Trate esse arquivo como uma senha.

Isto não protege contra um programa malicioso que já roda com a sua conta: ele pode encerrar qualquer app seu.

## Desenvolver

`.\testar.ps1` roda os testes unitários, desenha todas as telas em `render\`, testa e ataca a interface numa
área de trabalho invisível. Nada aparece na sua tela. Com `-Internet`, testa também os servidores de verdade.

| Arquivo | Papel |
|---|---|
| `app.rs` | janelas, eventos, ações |
| `ui/` | desenho das telas |
| `gfx.rs`, `theme.rs` | Direct2D e paleta |
| `services.rs` | threads de dados |
| `input.rs`, `taskbar.rs`, `wins.rs` | teclado, barra do Windows, janelas dos outros |
| `tray.rs`, `ui/peek.rs` | bandeja, prévia das janelas |
| `parse.rs`, `search.rs`, `edit.rs` | texto, busca, cursor e seleção |
| `cidades.rs` | cidade mais próxima, sem rede |
| `papel.rs`, `acervos.rs` | galeria, downloads, onda e os acervos |
| `vivo.rs`, `vivo/` | papéis animados, num processo separado |
| `spotify.rs`, `spotify/` | conta do Spotify e o aparelho que toca |
| `idioma.rs`, `idiomas/` | traduções |
| `guarda.rs`, `ataque.rs` | proteções e os ataques que as testam |

## Licença

[MIT](LICENSE).
