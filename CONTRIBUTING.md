# Como contribuir

Comece pelas [primeiras tarefas](docs/first-tasks.md) ou abra uma issue contando o que quer mudar antes de um trabalho grande.

## Preparar

Rust 1.97.1 ou mais novo (veja o [README](README.md#instalar)). Os testes da extensão e do site rodam no Playwright e pedem Node 24.

## Antes de abrir o PR

```sh
cargo fmt --check
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace
cargo test -p fetchrush-engine --test chaos --test properties -- --include-ignored   # motor
cargo test -p fetchrush-cli --test kill -- --include-ignored                             # linha de comando
node --test qa/shelf.test.ts                                                            # tempos da prateleira, sem navegador
```

O resto roda no GitHub, em dois workflows:

| Workflow | O que testa | Quando roda |
|---|---|---|
| `ci` | formatação, clippy, a suíte inteira, os testes longos, a versão final e a extensão no Chromium, em Linux e Windows. Guarda os binários de cada sistema | todo PR; na `main`, quando muda algo além da página e da documentação |
| `page` | a página em Chromium, Firefox e WebKit, de 320 a 1920 px, nos dois temas | quando muda `site/`, `qa/` ou o design system |

O macOS só entra no `ci` quando ele é disparado à mão com a opção ligada: rode a suíte no seu.

### Ver a página sem abrir navegador

O `page` guarda por 14 dias as fotos tiradas no Chromium, no artefato `page-photos`:

```sh
gh run list --workflow page --limit 5
gh run download ID -n page-photos -D qa/test-results/photos
```

`{light,dark}-{largura}-fold.png` é a primeira dobra, `-full` a página inteira e `shelf-*` os estados da prateleira. Quem muda `site/` copia nove delas para `docs/evidence/design/`, nas larguras 375, 768 e 1440: `{light,dark}-{largura}-full.png` vira `site-{light,dark}-{largura}.png`, e `dark-{largura}-fold.png` vira `site-fold-{largura}.png`.

Para rodar os mesmos testes no seu computador, o que abre os três navegadores sem janela:

```sh
cd qa && npm ci && npx playwright install chromium firefox webkit
npx playwright test
```

### Ferramentas

As ferramentas do projeto são tarefas do `cargo xtask`: `rules` tira cada regra contra arquivo corrompido e confere que um teste falha, `measure` refaz a medida de 1 e 8 conexões e `capture` refaz os prints da janela (só no macOS). O vídeo sai de um teste, e a capa é um quadro dele. Sem um Mac, `gh workflow run ci.yml -f images=true` refaz tudo no GitHub e deixa no artefato `window-images`.

```sh
KITTEST_RECORD=1 cargo test -p fetchrush-app --features video --test walkthrough
ffmpeg -y -ss 14.5 -i site/media/fetchrush.mp4 -frames:v 1 site/media/fetchrush-poster.png
```

Os testes usam só `127.0.0.1`, nas portas 4751 a 4759, e pastas temporárias. Nunca apontam para a sua lista de downloads.

## Como o código é organizado

- Regra de negócio sem rede, disco ou relógio fica em `crates/engine/src/domain/`.
- Uma dependência nova precisa de motivo; a versão é travada com `=` no `Cargo.toml` da raiz.
- Correção de erro vem com o teste que falhava.
- Na tela: teclado, foco visível, contraste AA e a opção de reduzir movimento.
- Textos para pessoas em português do Brasil.

## Commits

Uma linha, `tipo: descrição curta` (`feat`, `fix`, `test`, `docs`, `chore`, `ci`).
