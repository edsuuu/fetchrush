# Extensão do Puxa

Manda para o Puxa os links e, se você quiser, os downloads do navegador. Funciona em navegadores Chromium (Chrome, Edge, Brave). Não está em loja: é carregada desta pasta.

## Carregar

1. Deixe o Puxa com a API no ar: rode `puxa servir`. Ele diz a porta (4260 de fábrica) e onde está o token.
2. No navegador, abra `chrome://extensions` (ou `edge://extensions`) e ligue o **Modo do desenvolvedor**.
3. Clique em **Carregar sem compactação** e escolha esta pasta, `extensao/`.
4. Nos detalhes da extensão, abra **Opções da extensão**.
5. Cole o token, que é o conteúdo do arquivo `api.token`:

   | Sistema | Onde fica |
   |---|---|
   | macOS | `~/Library/Application Support/puxa/api.token` |
   | Linux | `~/.local/share/puxa/api.token` |
   | Windows | `%APPDATA%\puxa\data\api.token` |

   Com a variável `PUXA_DIR` definida, o arquivo está dentro dela.
6. Clique em **Salvar e testar a conexão**. A resposta certa é "Conectado ao Puxa".

## Usar

- **Botão direito num link, "Baixar com Puxa".** O link entra na fila Principal. O ícone da extensão mostra `ok` ou `!`; passe o mouse para ler o motivo.
- **Assumir downloads.** Vem desligado. Ligado, o Puxa pede o arquivo ao servidor antes de tudo, e o navegador só é cancelado se o Puxa receber o mesmo tamanho que o navegador viu.

## Quando o navegador continua o download

- O Puxa está fechado ou o token não confere.
- O servidor recusa o Puxa, por exemplo porque o arquivo pede login (a extensão não manda cookies).
- O navegador não sabe o tamanho, o Puxa vê outro tamanho ou recebe uma página no lugar do arquivo.
- O endereço é `blob:` ou `data:`.

## Limites

- Se o servidor aceita o primeiro pedido do Puxa e recusa os seguintes, o navegador já foi cancelado: baixe de novo pelo navegador, com "Assumir downloads" desligado.
- Download que nasce de um formulário enviado (POST) costuma ser recusado pela conferência de tamanho e fica no navegador. Se a mesma URL devolver, num pedido comum, outro arquivo do mesmo tamanho, o Puxa baixa esse outro.
- Um arquivo pequeno pode terminar no navegador antes de o Puxa responder; aí os dois ficam com uma cópia.
- A extensão não age em janelas anônimas, a não ser que você permita nos detalhes dela.

## Testar

Da raiz do projeto:

```sh
node --test extensao/testes/simulado.test.mjs   # `chrome` simulado contra a API de verdade
node extensao/testes/navegador.mjs              # Chrome instalado, sem janela, em perfil temporário
```

Outro caminho do Chrome vai na variável `CHROME`. O menu de contexto é testado só no simulado: não há como clicar nele sem janela.
