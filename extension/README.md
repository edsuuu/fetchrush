# Extensão do Fetchrush

Manda para o Fetchrush os links e, se você quiser, os downloads do navegador. Funciona em navegadores Chromium (Chrome, Edge, Brave). Não está em loja: é carregada desta pasta.

## Carregar

1. Deixe o Fetchrush com a API no ar: rode `fetchrush serve`. Ele diz a porta (4260 de fábrica) e onde está o token.
2. No navegador, abra `chrome://extensions` (ou `edge://extensions`) e ligue o **Modo do desenvolvedor**.
3. Clique em **Carregar sem compactação** e escolha esta pasta, `extension/`.
4. Nos detalhes da extensão, abra **Opções da extensão**.
5. Cole o token, que é o conteúdo do arquivo `api.token`:

   | Sistema | Onde fica |
   |---|---|
   | macOS | `~/Library/Application Support/fetchrush/api.token` |
   | Linux | `~/.local/share/fetchrush/api.token` |
   | Windows | `%APPDATA%\fetchrush\data\api.token` |

   Com a variável `FETCHRUSH_DIR` definida, o arquivo está dentro dela.
6. Clique em **Salvar e testar a conexão**. A resposta certa é "Conectado ao Fetchrush".

## Usar

- **Botão direito num link, "Baixar com Fetchrush".** O link entra na fila Principal. O ícone da extensão mostra `ok` ou `!`; passe o mouse para ler o motivo.
- **Assumir downloads.** Vem desligado. Ligado, o Fetchrush pede o arquivo ao servidor antes de tudo, e o navegador só é cancelado se o Fetchrush receber o mesmo tamanho que o navegador viu.

## Quando o navegador continua o download

- O Fetchrush está fechado ou o token não confere.
- O servidor recusa o Fetchrush, por exemplo porque o arquivo pede login (a extensão não manda cookies).
- O navegador não sabe o tamanho, o Fetchrush vê outro tamanho ou recebe uma página no lugar do arquivo.
- O endereço é `blob:` ou `data:`.

## Limites

- Se o servidor aceita o primeiro pedido do Fetchrush e recusa os seguintes, o navegador já foi cancelado: baixe de novo pelo navegador, com "Assumir downloads" desligado.
- Download que nasce de um formulário enviado (POST) costuma ser recusado pela conferência de tamanho e fica no navegador. Se a mesma URL devolver, num pedido comum, outro arquivo do mesmo tamanho, o Fetchrush baixa esse outro.
- Um arquivo pequeno pode terminar no navegador antes de o Fetchrush responder; aí os dois ficam com uma cópia.
- A extensão não age em janelas anônimas, a não ser que você permita nos detalhes dela.

## Testar

Da raiz do projeto:

```sh
cd qa && npm ci && npx playwright install chromium    # só na primeira vez
npx playwright test --project extension-api           # `chrome` simulado contra a API de verdade
npx playwright test --project extension               # Chromium do Playwright, sem janela, em perfil temporário
```

O menu de contexto é testado só no simulado: não há como clicar nele sem janela.
