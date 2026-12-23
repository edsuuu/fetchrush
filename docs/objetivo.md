# Puxa: objetivo

## Para quem é

Quem baixa arquivos grandes da web (imagens de sistema, instaladores, vídeos de conteúdo livre, conjuntos de dados) em conexão que cai ou em servidor lento por conexão, e hoje usa o gerenciador do navegador ou o IDM.

## O que a pessoa consegue

1. Cola um endereço, ou clica num link no navegador, e o arquivo baixa em vários trechos ao mesmo tempo.
2. A rede cai, o notebook fecha ou o programa morre: ao voltar, o download continua de onde parou. Se o arquivo mudou no servidor, recomeça sozinho e avisa. O arquivo final nunca sai misturado nem pela metade.
3. Organiza: filas com horário para começar e parar, categorias com pasta própria, limite de velocidade.
4. Usa o mesmo motor pela linha de comando, sem abrir a janela.

## Critérios de aceite

Todos conferidos em `127.0.0.1`, com arquivos gerados na hora e o servidor de falhas do projeto (`puxa-falhas`). "SHA igual" é o SHA-256 do arquivo final comparado com o da origem.

### Integridade

1. Arquivo de 64 MiB baixado em 8 trechos: SHA igual.
2. Servidor que corta toda resposta depois de 300 KiB: conclui, SHA igual.
3. Servidor que ignora `Range` e responde 200: conclui em fluxo único, SHA igual, e a lista mostra "não retoma".
4. O arquivo muda no servidor no meio do download (ETag novo) e o servidor honra `If-Range`: o Puxa descarta o que tinha, recomeça e entrega a versão nova inteira, SHA igual ao da versão nova. O teste confere no contador do servidor que houve pedido depois da troca.
5. Igual ao 4, com servidor que ignora `If-Range` e responde 206 com o ETag novo: mesmo resultado.
6. Servidor que mente o tamanho:
   a. anuncia mais do que entrega: o download termina em "erro" e não existe arquivo com o nome final;
   b. responde `Content-Range` com início ou total diferente do pedido: nenhum byte é escrito fora do lugar; termina em erro ou recomeça, nunca conclui com conteúdo errado;
   c. entrega mais bytes do que o trecho pedido: o excedente é descartado, SHA igual.
7. Processo morto com SIGKILL 20 vezes em momentos sorteados (semente fixa) durante um download de 64 MiB: cada volta retoma, pelo menos uma retoma com progresso maior que zero, e o final tem SHA igual. No Windows, o mesmo teste mata com `TerminateProcess` (roda no CI).
8. Sem validador forte (sem `ETag` e sem `Last-Modified`, ou só ETag fraco): baixa em uma conexão; ao retomar, recomeça do zero; SHA igual.
9. Enquanto o download não terminou, só existe `nome.ext.puxa`. O nome final aparece apenas com o arquivo completo.
10. Já existe um arquivo com o mesmo nome na pasta: o novo vira `nome (1).ext`. Nada é sobrescrito.

### Velocidade e controle

11. Servidor limitado a 1 MiB/s por conexão, arquivo de 32 MiB: com 8 conexões termina em no máximo 1/4 do tempo de 1 conexão.
12. Divisão dinâmica: quando uma conexão termina o trecho dela e sobram 2 MiB ou mais em outro, ela assume a metade final desse outro. Conferido pelos intervalos que o servidor recebeu e pelo SHA igual.
13. Limite global de 1 MiB/s: média medida em 10 s entre 0,85 e 1,10 MiB/s. Mudar o limite durante o download vale em até 2 s.
14. O servidor de teste nunca vê mais conexões simultâneas do que o configurado (padrão 8, de 1 a 16). Se ele recusa conexões extras com 429 ou 503, o download segue com as que funcionam.

### Organização

15. Fila com 2 simultâneos e 5 downloads nunca tem mais de 2 ativos. "Iniciar fila" e "Parar fila" funcionam; parar devolve os ativos para "na fila" sem perder progresso.
16. Fila com início às 03:00 e parada às 06:00 liga e desliga nesses horários (relógio passado como parâmetro no teste). Programa aberto às 04:00 liga a fila na hora.
17. Categorias: `.zip` cai na pasta da categoria "Compactados"; categoria criada pelo usuário com extensões próprias funciona. Nomes vindos do servidor ou da URL como `../../x`, `/etc/x`, `C:\x`, `CON`, vazio ou com 300 caracteres ficam sempre dentro da pasta escolhida.
18. Fechar e abrir o programa mantém lista, filas, categorias, ajustes e progresso.
19. Lote: 20 endereços colados, um por linha, criam 20 downloads. Linha inválida é apontada e nada é adicionado até ela ser corrigida ou removida.

### Aplicativo

20. A lista mostra nome, tamanho, progresso com os trechos, estado (na fila, conectando, baixando, pausado, concluído, erro), velocidade, tempo restante e fila. Ordena por qualquer coluna.
21. Adicionar, pausar, retomar, pausar tudo, remover (com opção de apagar o parcial), abrir pasta, iniciar e parar fila: tudo funciona só com teclado, com foco visível. Nenhum controle fica sem nome para leitor de tela (teste falha se houver).
22. Telas completas: vazio, conectando, erro com motivo e ação, concluído, nome de 200 caracteres sem estourar a coluna, 5.000 itens com rolagem fluida (quadro abaixo de 16 ms no teste), tema escuro e claro, em 760, 1100 e 1440 px de largura. Contraste AA conferido por teste dos tokens.
23. O painel de detalhe mostra cada trecho enchendo, a conexão de cada um, se o servidor retoma, a URL e a pasta.

### Linha de comando

24. `puxa baixar`, `adicionar`, `lista --json`, `remover` e `servir` usam o mesmo motor e a mesma pasta de dados do aplicativo. Erro sai com código diferente de zero e mensagem em uma linha. Ctrl-C pausa limpo; rodar de novo retoma.

### Navegador

25. API local: sem token ou com token errado responde 401; `Origin` de site responde 403; `Host` diferente de `127.0.0.1:porta` responde 403; corpo acima de 64 KiB responde 413; URL que não é `http` ou `https` responde 400. Escuta só em `127.0.0.1`.
26. A extensão (pasta `extensao/`, carregada à mão em navegador Chromium) envia o link pelo menu de contexto "Baixar com Puxa". Com "assumir downloads" ligado, cancela o download do navegador só depois que o Puxa aceitou; se o Puxa não responde, o navegador segue baixando. Provado com teste em Node contra a API real. O carregamento em navegador de verdade depende do dono (ver `docs/plano.md`, bloqueios).

### Rede e segurança

27. HTTPS com servidor local e autoridade de teste passada por `--ca`: SHA igual. Certificado desconhecido é recusado. Não existe opção para ignorar certificado.
28. Recusados com mensagem clara: esquema fora de `http` e `https`, usuário e senha dentro da URL, redirecionamento de `https` para `http`, mais de 10 redirecionamentos.
29. Quando a extensão informa o tamanho que o navegador viu e o servidor responde outro (caso típico: página de login no lugar do arquivo), o download termina em erro e nada é salvo com o nome final.

### Projeto

30. `cargo test --workspace` passa no macOS ARM64. `cargo check --workspace --no-default-features --target x86_64-pc-windows-msvc` passa. O CI compila e testa em macOS, Linux e Windows e entrega `puxa.exe` e `puxa-app.exe` como artefatos (só conta como provado depois de rodar no GitHub).
31. Quem nunca viu o projeto segue o README, baixa um arquivo do servidor de exemplo e confere o SHA.
32. `site/` abre sem build, mostra o produto na primeira dobra com dados medidos e passa no padrão de design do programa em 375, 768 e 1440 px.
33. Apache-2.0, `NOTICE`, guia de contribuição, código de conduta, política de segurança, modelos de issue e PR e lista de primeiras tarefas.

## Fora da v1

- Baixar site inteiro (site grabber) e captura de vídeo de páginas.
- Vídeo com DRM ou qualquer contorno de proteção de site: fora sempre.
- Login por site (HTTP Basic), cookies do navegador e proxy com senha. Quando entrar, a senha vai para o chaveiro do sistema, nunca para arquivo.
- FTP, HTTP/2 e HTTP/3 (a v1 fala HTTP/1.1, uma conexão por trecho).
- Firefox e publicação da extensão em loja.
- Lote por numeração (`arquivo[001-100]`), vigiar a área de transferência, sons, antivírus ao concluir, limite de volume por período, ícone na bandeja, abrir junto com o sistema, atualização automática.
- Conferir checksum informado pelo usuário.
- Instalador assinado para macOS e Windows.

## O que depende de terceiros

- Servidor sem `Range` ou sem validador forte não permite retomada nem trechos. O Puxa avisa e baixa em fluxo único.
- Servidor que anuncia um tamanho menor que o real em resposta 200 não é detectável pelo HTTP: o arquivo sai do tamanho anunciado.
- Download que exige sessão do navegador falha na v1 (sem cookies).
