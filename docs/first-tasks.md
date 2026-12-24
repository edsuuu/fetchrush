# Primeiras tarefas

Pequenas, isoladas e com um jeito claro de saber que terminaram.

| Tarefa | Onde começar | Pronto quando |
|---|---|---|
| Tratar `SIGTERM` como o Ctrl-C | `crates/cli/src/serve.rs` e `main.rs` | `kill` no `fetchrush serve` sai com código 0 e o download volta na próxima abertura |
| Conferir um SHA-256 informado (`fetchrush download --sha256`) | `crates/cli/src/main.rs` | soma diferente sai com erro; há teste com o `fetchrush-faults` |
| `fetchrush remove` pela API quando a janela está aberta | `crates/engine/src/api.rs` e `crates/cli/src/remote.rs` | hoje sai com código 3; passa a remover, com teste em `api_cli.rs` |
| Testar Enter depois de um clique em Categorias | `crates/app/tests/screens.rs` | o teste falha se o foco voltar para "Fechar" |
| Abrir o Fetchrush no Windows e no Linux e relatar | [README](../README.md#instalar) | uma issue com o que funcionou e o que não |
| Conferir a janela com VoiceOver ou NVDA | `crates/app/src/components.rs` | uma issue com cada controle sem nome ou fora de ordem |
| Extensão para Firefox | `extension/manifest.json` | carrega como extensão temporária e passa no teste simulado |
