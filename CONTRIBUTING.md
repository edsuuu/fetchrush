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
(cd qa && npm ci && npx playwright install chromium firefox webkit)                  # só na primeira vez
(cd qa && npx playwright test)                                                       # extensão e site
node --test qa/shelf.test.ts                                                            # tempos da prateleira, sem navegador
```

Quem muda `site/` troca as fotos `docs/evidence/design/site-*.png` pelas do artefato `page-photos`, que o workflow `page` guarda a cada execução.

As ferramentas do projeto são tarefas do `cargo xtask`: `rules` tira cada regra contra arquivo corrompido e confere que um teste falha, `measure` refaz a medida de 1 e 8 conexões e `capture` refaz os prints da janela (só no macOS). O vídeo sai de um teste, e a capa é um quadro dele:

```sh
KITTEST_RECORD=1 cargo test -p fetchrush-app --features video --test walkthrough
ffmpeg -y -ss 22 -i site/media/fetchrush.mp4 -frames:v 1 site/media/fetchrush-poster.png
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
