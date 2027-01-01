# Guia do Rovy

[In English](GUIDE.md) · [Voltar ao projeto](../LEIAME.md)

[Instalar](#instalar) · [A barra](#a-barra) · [Busca](#busca) · [Papéis de parede](#papéis-de-parede) · [Papéis animados](#papéis-animados) · [Temas](#temas) · [Player](#player) · [Sistema](#sistema) · [Atualizar ou remover](#atualizar-ou-remover) · [Problemas](#problemas)

## Instalar

1. Abra a [versão mais recente](https://github.com/ArthurEnsolarado/Rovy/releases/latest). Em **Assets**, baixe o
   `Rovy-…-windows-x64.zip`. Os arquivos **Source code** são para quem programa.
2. Clique direito no zip, escolha **Extrair Tudo** e abra a pasta extraída.
3. Abra o `rovy.exe`. O Rovy não tem assinatura digital, então o Windows pode mostrar **O Windows protegeu o computador**. Se
   você baixou da página acima e quer continuar, clique em **Mais informações** e depois em **Executar assim mesmo**.
4. A barra aparece no alto da tela. Para ter ela todo dia, clique direito no vazio da barra, escolha
   **Configurar o Rovy** e ligue **Geral → Abrir junto com o Windows**.

![Configurações gerais](guia/pt/geral.png)

O Rovy se instala em `%LOCALAPPDATA%\Programs\Rovy` e roda dali. O zip e a pasta extraída podem ser apagados.

Para conferir o arquivo baixado, compare o resultado disto com o SHA-256 escrito na release:

```powershell
Get-FileHash .\Rovy-*-windows-x64.zip
```

## A barra

**Esquerda: seus apps**

![Lado esquerdo da barra](guia/pt/barra-esquerda.png)

| Faça isto | E |
|---|---|
| Clique no gato | abre a busca |
| Clique direito no gato ou no vazio da barra | atalhos do Windows e **Configurar o Rovy** |
| Pare o mouse num app | prévia ao vivo das janelas dele |
| Clique direito num app | ver as janelas, fixar ou soltar |
| Clique do meio num app | abre outra janela |

**Meio: hora e música**

![Meio da barra](guia/pt/barra-meio.png)

Clique para abrir o relógio e o calendário, ou o player inteiro quando há música.

**Direita: o PC**

![Lado direito da barra](guia/pt/barra-direita.png)

Clique num instrumento para abrir o painel dele. O que não cabe vai para o `+2`. A seta abre a bandeja, e o canto mostra a
área de trabalho. A roda do mouse na barra muda o volume.

![Calendário, clima, timer e controles](guia/pt/paineis.png)

Para escolher os instrumentos, abra **Configurar o Rovy → Barra**.

## Busca

Aperte **Win** e escreva. Ela acha apps, pastas, arquivos, projetos e configurações do Windows. Tab troca de grupo.

![Busca](guia/pt/busca.png)

Ela também entende `18% de 240`, `timer 10 min`, `foco 25`, `tarefa remédio 22h` e `evento dentista sex 14h`.

## Papéis de parede

1. Abra **Configurar o Rovy** e, em **Aparência**, clique em **Escolher** ao lado de Papéis de parede.
2. Escolha uma categoria ou escreva o que quer no campo de busca.
3. Nas telas em miniatura do alto, clique numa para trocar só aquele monitor. **Todas as telas** troca todos.
4. Clique numa imagem. O Rovy baixa a original e aplica.

![Galeria de papéis de parede](guia/pt/papeis.png)

O que você usou fica em **Baixados**.

## Papéis animados

1. Na galeria, abra **Animados**.
2. Cole um link do YouTube, do X ou de outro site, ou clique em **Escolher arquivo…** para usar um vídeo ou GIF do PC.
3. Ajuste som, velocidade, qualidade e quadros por segundo ali mesmo.

![Papéis animados](guia/pt/animados.png)

Ele pausa quando ninguém vê ou com um jogo em tela cheia. **Desligar** devolve o papel parado.

## Temas

Abra **Configurar o Rovy**. Em **Aparência**, clique num visual: ele troca na hora.

![Temas](guia/pt/aparencia.png)

## Player

Clique na música no meio da barra. Com a letra ligada, clique num verso para pular até ele. A roda do mouse no player muda só
o volume da música.

![Player com letra](guia/pt/player.png)

Para buscar e tocar suas listas por aqui, ligue a sua conta do Spotify: o painel do player ensina. Precisa do Premium.

## Sistema

Clique em CPU, RAM ou rede na barra. Cada peça tem a própria página, e a lista mostra os programas mais pesados. Clique num
deles para mostrar a janela, abrir a pasta ou encerrar.

![Painéis do sistema](guia/pt/sistema.png)

## Atualizar ou remover

**Atualizar:** baixe a versão nova, extraia e abra o `rovy.exe`. Ele fecha a antiga e toma o lugar dela. Vindo da 0.2.6 ou
de antes, feche o Rovy primeiro.

**Remover:**

1. Em **Configurar o Rovy → Geral**, desligue **Abrir junto com o Windows**.
2. Clique em **Fechar Rovy**. A barra do Windows volta.
3. Apague a pasta `%LOCALAPPDATA%\Programs\Rovy` e o atalho do Rovy no menu Iniciar.
4. Seus ajustes e papéis baixados ficam em `%APPDATA%\Rovy`. Apague essa pasta também se não quiser guardar.

## Problemas

**A barra do Windows não voltou.** Aperte Win + R, cole isto e dê Enter:

```
"%LOCALAPPDATA%\Programs\Rovy\rovy.exe" --restore
```

**A tecla Win abre o menu do Windows.** Tem um programa aberto como administrador na frente, e aí o Windows não entrega o
teclado a apps comuns. Clique em outra janela e tente de novo.

**A barra sumiu.** Ela se esconde em jogos e vídeos em tela cheia. Aperte Win para trazer de volta.

**Outra coisa?** [Abra uma issue](https://github.com/ArthurEnsolarado/Rovy/issues) com a versão do seu Windows e o que você
estava fazendo. Cubra nomes e mensagens nos prints.
