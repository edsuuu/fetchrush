# Como contribuir

Comece pelas [primeiras tarefas](docs/primeiras-tarefas.md) ou abra uma issue contando o que quer mudar antes de um trabalho grande.

## Preparar

Rust 1.97.1 ou mais novo (veja o [README](README.md#instalar)). Os testes da extensão e do site pedem Node 24. O da extensão usa o Chrome instalado; o do site, os navegadores do Playwright.

## Antes de abrir o PR

```sh
cargo fmt --check
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace
cargo test -p puxa-motor --test caos --test propriedades -- --include-ignored   # motor
cargo test -p puxa-cli --test matar -- --include-ignored                        # motor
node --test extensao/testes/simulado.test.mjs                                   # extensão
(cd qa && npm ci && npx playwright-core install chromium firefox webkit)        # site, só na primeira vez
node qa/capturar.mjs                                                            # site
```

Quem muda `site/` refaz as imagens com `node qa/capturar.mjs --gravar`.

Os testes usam só `127.0.0.1`, nas portas 4261 a 4269, e pastas temporárias. Nunca apontam para a sua lista de downloads.

## Como o código é organizado

- Regra de negócio sem rede, disco ou relógio fica em `crates/motor/src/dominio/`.
- Uma dependência nova precisa de motivo; a versão é travada com `=` no `Cargo.toml` da raiz.
- Correção de erro vem com o teste que falhava.
- Na tela: teclado, foco visível, contraste AA e a opção de reduzir movimento.
- Textos para pessoas em português do Brasil.

## Commits

Uma linha, `tipo: descrição curta` (`feat`, `fix`, `test`, `docs`, `chore`, `ci`).
