# Fetchrush

Gerenciador de downloads em Rust: baixa o arquivo em vários trechos ao mesmo tempo e retoma o que caiu. Tem janela, linha de comando e uma extensão para navegadores Chromium. [English](README.en.md)

![Janela do Fetchrush: uma faixa por download, e a primeira aberta com cada conexão](site/media/window-dark.png)

## O que faz

- Divide o arquivo em até 16 trechos e junta tudo no fim. O nome final só aparece com o arquivo inteiro.
- Retoma depois de queda de rede, de o programa morrer ou de o computador desligar. Na janela e no `fetchrush serve`, volta sozinho quando a rede volta. Se o arquivo mudou no servidor, recomeça e avisa.
- Filas com agenda, categorias com pasta própria e limite de velocidade.
- O mesmo motor na linha de comando (`fetchrush`) e na janela (`fetchrush-app`).

Numa medida com o servidor de teste do projeto, limitado a 1 MiB/s por conexão, 32 MiB levaram 4,30 s com 8 conexões e 32,51 s com 1 ([dados](docs/evidence/measurements.json)). Em um site de verdade, o ganho depende de o servidor limitar cada conexão.

## Instalar

Ainda não há instalador: compile do código. É preciso o [Rust](https://rustup.rs) 1.97.1 ou mais novo.

| Sistema | O que mais é preciso | Situação |
|---|---|---|
| macOS (Apple Silicon) | ferramentas de linha de comando da Apple (`xcode-select --install`) | testado, com a janela aberta |
| Windows | ferramentas de compilação do Visual Studio (C++). Sem o NASM instalado, defina `AWS_LC_SYS_PREBUILT_NASM=1` | compilado e testado no CI; ninguém abriu a janela |
| Linux | um compilador C (`build-essential` no Ubuntu); para a janela, um ambiente gráfico com fontconfig, libxkbcommon e Vulkan ou OpenGL | compilado e testado no CI (Ubuntu); ninguém abriu a janela |

```sh
git clone https://github.com/edsuuu/fetchrush
cd fetchrush
cargo build --release
```

Os binários ficam em `target/release/`: `fetchrush` e `fetchrush-app`.

## Primeiro download

O projeto traz um servidor de exemplo, que publica um arquivo gerado na hora em `127.0.0.1:4759`. Assim dá para experimentar sem usar a internet.

Num terminal, deixe o servidor rodando (64 MiB, 1 MiB/s por conexão):

```sh
cargo run --release -p fetchrush-faults -- --size 64 --rate 1024
```

Ele mostra o endereço e o SHA-256 do arquivo. Em outro terminal, na pasta do projeto:

```sh
cargo run --release -p fetchrush-cli -- download http://127.0.0.1:4759/example.bin -o downloads
```

Aperte Ctrl-C no meio e rode o mesmo comando de novo: ele continua de onde parou. No fim, confira que o SHA-256 é o que o servidor mostrou:

```sh
shasum -a 256 downloads/example.bin        # macOS
sha256sum downloads/example.bin            # Linux
Get-FileHash downloads\example.bin         # Windows (PowerShell)
```

### Com a janela aberta

A janela (`cargo run --release -p fetchrush-app`) usa a porta 4260 para a API local e não disputa a 4759 com o servidor de exemplo. Cole o endereço em **Adicionar**.

Pelo terminal, com a janela ou o `fetchrush serve` aberto, o `download` sai com o código 3, porque a lista já está em uso. Use o `add`, que entrega o endereço a quem está aberto:

```sh
cargo run --release -p fetchrush-cli -- add http://127.0.0.1:4759/example.bin -o downloads
cargo run --release -p fetchrush-cli -- list
```

## Linha de comando

| Comando | O que faz |
|---|---|
| `fetchrush download URL... [-o PASTA] [--connections N] [--limit 1,5M]` | Baixa agora. Rodar de novo retoma |
| `fetchrush add URL... [--queue NOME] [-o PASTA]` | Põe na fila. O que está na lista com erro, com o mesmo endereço e a mesma pasta, continua de onde parou |
| `fetchrush serve [--port N \| --no-api] [--until-done]` | Baixa as filas, obedece à agenda e atende a API local |
| `fetchrush list [--json]` | Mostra os downloads |
| `fetchrush remove ID [--delete-partial]` | Tira da lista, também com a janela ou o `serve` aberto. Arquivo concluído não é apagado |

Sem `-o`, os dois gravam em lugares diferentes: `download` usa a pasta atual; `add` usa a pasta padrão dos ajustes, que de fábrica é a de downloads do sistema, com uma subpasta por categoria (um `.zip` vai para `Compactados`).

A lista fica na pasta de dados do sistema, ou na pasta da variável `FETCHRUSH_DIR`.

## Extensão do navegador

Carregada à mão, sem loja. O passo a passo está em [extension/README.md](extension/README.md).

## Limites conhecidos

- **Testado só em `127.0.0.1`.** Nenhum download de site real foi feito. No Windows e no Linux, os testes automáticos passam no CI, mas a janela não foi aberta por uma pessoa.
- **Sem cookies nem login.** Download que exige a sessão do navegador falha.
- **Um `fetchrush download` por pasta de dados.** Com a janela, o `serve` ou outro `download` aberto, ele sai com o código 3. Para rodar dois, use `FETCHRUSH_DIR` diferentes e pastas de destino diferentes.
- **Duas pastas de dados sobre a mesma pasta de destino** não se enxergam e podem misturar um arquivo.
- **Disco sem link (exFAT, FAT32):** na troca para o nome final há uma janela de milésimos em que outro programa pode criar o mesmo nome e ser sobrescrito.
- **Servidor que não informa o tamanho** e encerra fechando a conexão: um corte no meio é igual ao fim. O Fetchrush conclui e avisa que o tamanho não foi informado.
- **Servidor sem `Range` ou sem validador forte** (ETag ou data) baixa em uma conexão só e não retoma.
- **Queda de rede longa:** na janela e no `fetchrush serve`, o download espera e tenta de novo sozinho, a cada 5 minutos no máximo. Depois de cerca de um dia sem nenhum byte novo, para com erro, e aí volta por "Tentar de novo" ou pelo mesmo `fetchrush add`. Um endereço que não existe também leva esse dia para virar erro, com o motivo na lista. O `fetchrush download` desiste em alguns minutos (cerca de 1, se a conexão é recusada na hora): rodar de novo continua.
- **"Assumir downloads" vem desligado** na extensão: ligado, o navegador é cancelado depois do primeiro pedido do Fetchrush; se o servidor recusar os seguintes, é preciso baixar de novo pelo navegador.
- **Só HTTP e HTTPS (HTTP/1.1).** Sem FTP, sem captura de vídeo de páginas e sem contornar DRM ou proteção de site.
- **Limite de velocidade baixo** entrega os bytes em saltos; a média fica no limite.
- **Disco externo desligado** cuja pasta de montagem continua vazia (comum no Linux): se ela for a própria pasta de destino, o download recomeça do zero.
- **Leitor de tela** (VoiceOver, NVDA) não foi testado.

A lista completa está em [docs/goal.md](docs/goal.md).

## Desenvolver

Veja [CONTRIBUTING.md](CONTRIBUTING.md) e as [primeiras tarefas](docs/first-tasks.md). A arquitetura está em [docs/architecture.md](docs/architecture.md).

## Licença

[Apache-2.0](LICENSE). Fontes e ícones mantêm as licenças deles; veja o [NOTICE](NOTICE).
