# Fetchrush: objetivo

## Para quem é

Quem baixa arquivos grandes da web (imagens de sistema, instaladores, vídeos de conteúdo livre, conjuntos de dados) em conexão que cai ou em servidor lento por conexão, e hoje usa o gerenciador do navegador ou o IDM.

## O que a pessoa consegue

1. Cola um endereço, ou clica num link no navegador, e o arquivo baixa em vários trechos ao mesmo tempo.
2. A rede cai, o notebook fecha ou o programa morre: ao voltar, o download continua de onde parou. Se o arquivo mudou no servidor, recomeça sozinho e avisa. O arquivo final nunca sai misturado nem pela metade.
3. Organiza: filas com horário para começar e parar, categorias com pasta própria, limite de velocidade.
4. Usa o mesmo motor pela linha de comando, sem abrir a janela.

## Critérios de aceite

Todos conferidos em `127.0.0.1`, com arquivos gerados na hora e o servidor de falhas do projeto (`fetchrush-faults`). "SHA igual" é o SHA-256 do arquivo final comparado com o da origem. Os números não mudam depois de publicados: os critérios 34 a 40 entraram na revisão do plano e ficam na seção do assunto deles.

### Integridade

1. Arquivo de 64 MiB baixado em 8 trechos: SHA igual.
2. Servidor que corta toda resposta depois de 300 KiB: conclui, SHA igual.
3. Servidor que ignora `Range` e responde 200: conclui em fluxo único, SHA igual, e a lista mostra "não retoma".
4. O arquivo muda no servidor no meio do download (ETag novo) e o servidor honra `If-Range`: o Fetchrush descarta o que tinha, recomeça e entrega a versão nova inteira, SHA igual ao da versão nova. O teste confere no contador do servidor que houve pedido depois da troca.
5. Igual ao 4, com servidor que ignora `If-Range` e responde 206 com o ETag novo: mesmo resultado.
6. Servidor que mente o tamanho:
   a. anuncia mais do que entrega: o download termina em "erro" e não existe arquivo com o nome final;
   b. responde `Content-Range` com início ou total diferente do pedido: nenhum byte é escrito fora do lugar; termina em erro ou recomeça, nunca conclui com conteúdo errado;
   c. entrega mais bytes do que o trecho pedido: o excedente é descartado, SHA igual.
7. Processo morto com SIGKILL 20 vezes em momentos sorteados (semente fixa) durante um download de 64 MiB: cada volta retoma, pelo menos uma retoma com progresso maior que zero, e o final tem SHA igual. No Windows, o mesmo teste mata com `TerminateProcess` (roda no CI).
8. Sem validador forte (sem `ETag` e sem `Last-Modified`, só ETag fraco, ou só `Last-Modified` sem um `Date` pelo menos 1 segundo depois dele): baixa em uma conexão; ao retomar, recomeça do zero; SHA igual.
9. Enquanto o download não terminou, só existe `nome.ext.fetchrush`. O nome final aparece apenas com o arquivo completo.
10. Já existe um arquivo com o mesmo nome na pasta: o novo vira `nome (1).ext`. Nada é sobrescrito, nem quando o outro arquivo aparece no último instante: o teste cria `nome.ext` depois que o download começou, e os dois arquivos existem no fim, cada um com o seu conteúdo.
34. Tamanhos de borda e resposta sem tamanho:
    a. arquivos de 0 byte, 1 byte, 300 KiB e 1 MiB + 1 byte: concluem, SHA igual;
    b. resposta `chunked` sem tamanho, inteira: conclui em fluxo único, SHA igual, e a lista mostra progresso sem porcentagem;
    c. resposta `chunked` cortada no meio: nunca conclui com o pedaço. Tenta de novo e, se o corte persiste, termina em "erro" sem arquivo com o nome final;
    d. corpo sem tamanho que termina pelo fechamento da conexão: conclui com o aviso "o servidor não informou o tamanho".
35. Redirecionador que manda cada pedido para um de dois caminhos com o mesmo conteúdo e ETags diferentes: conclui, SHA igual, zero recomeços. Depois de uma morte, a retomada pede direto ao caminho guardado e continua de onde parou.
36. Servidor que ignora `Range` e corta sempre aos 300 KiB, ou que ignora `Range` e anuncia 1.000 bytes a mais: termina em "erro" com o motivo dentro do tempo limite do teste, com no máximo 5 reinícios contados no servidor e sem arquivo com o nome final.
37. Conexão que fica muda depois de N bytes, sem fechar: é abandonada quando passa o tempo sem receber byte, o download conclui e o SHA é igual. Com limite de velocidade baixo, a espera pela vez de receber não conta como silêncio.
38. Processo morto durante a finalização (antes de o nome final aparecer, com os dois nomes na pasta e depois de o `.fetchrush` sumir): ao voltar, o download está "concluído", existe um arquivo só, com SHA igual, e o servidor não recebeu pedido de corpo.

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
22. Telas completas: vazio, conectando, tamanho desconhecido, erro com motivo e ação, concluído, nome de 200 caracteres sem estourar a coluna, 5.000 itens, tema escuro e claro, em 760, 1100 e 1440 px de largura. Com 5.000 itens, a suíte comum confere que só as linhas visíveis são desenhadas; a fluidez é medida à parte, em `--release`: mediana de pelo menos 100 quadros abaixo de 16 ms, com o número gravado em `docs/evidence/frame.json`. Contraste AA conferido por teste dos tokens.
23. O painel de detalhe mostra cada trecho enchendo, a conexão de cada um, se o servidor retoma, a URL e a pasta.

### Linha de comando

24. `fetchrush download`, `add`, `list --json`, `remove` e `serve` usam o mesmo motor e a mesma pasta de dados do aplicativo. Erro sai com código diferente de zero e mensagem em uma linha. Ctrl-C pausa limpo; rodar de novo retoma.
39. Com outra instância segurando a pasta de dados: `download`, `remove` e `serve` saem com código diferente de zero e uma linha que diz quem está aberto e o que fazer; `add` e `list` usam a API da outra instância e, se ela não responde (caso de um `fetchrush download` em outro terminal, que não tem API), saem do mesmo jeito. Nenhum deles espera para sempre nem escreve na pasta de dados.

### Navegador

25. API local: sem token ou com token errado responde 401; `Origin` de site responde 403; `Host` diferente de `127.0.0.1:port` responde 403; corpo acima de 64 KiB responde 413; URL que não é `http` ou `https` responde 400. Escuta só em `127.0.0.1`.
26. A extensão (pasta `extension/`, carregada à mão em navegador Chromium) envia o link pelo menu de contexto "Baixar com Fetchrush". "Assumir downloads" vem desligado. Ligado, o navegador só é cancelado depois que o Fetchrush pediu o arquivo ao servidor e recebeu o mesmo tamanho que o navegador viu. Em qualquer outro caso o navegador segue baixando: Fetchrush fora do ar, servidor que recusa o Fetchrush (403 por falta da sessão), tamanho diferente, tamanho que o navegador não sabe, página HTML no lugar do arquivo e endereço `blob:` ou `data:`. Provado de dois jeitos: teste com um `chrome` simulado contra a API real, e teste que carrega `extension/` no Chromium do Playwright, sem janela e em perfil temporário, e confere três coisas: o Fetchrush recebeu, o navegador cancelou e, com a API fora do ar, o navegador concluiu. O uso no navegador do dono depende dele.

### Rede e segurança

27. HTTPS com servidor local e autoridade de teste passada por `--ca`: SHA igual. Certificado desconhecido é recusado. Não existe opção para ignorar certificado.
28. Recusados com mensagem clara: esquema fora de `http` e `https`, usuário e senha dentro da URL, redirecionamento de `https` para `http`, mais de 10 redirecionamentos.
29. Página no lugar do arquivo:
    a. quando a extensão informa o tamanho que o navegador viu e o servidor responde outro, o download termina em erro e nada é salvo com o nome final;
    b. em qualquer entrada (janela, linha de comando, menu de contexto), se o servidor responde `text/html` ou `application/xhtml+xml` e o nome do arquivo não termina em `.html`, `.htm` ou `.xhtml`, o download termina em "erro: o servidor devolveu uma página, talvez peça login" e nada é salvo com o nome final.
40. Servidor que manda `Content-Encoding: gzip` mesmo recebendo `Accept-Encoding: identity`: se o nome termina em `.gz` ou `.tgz`, os bytes são gravados como vieram e o SHA é igual ao do arquivo no servidor; se o nome é `.iso`, termina em erro com o motivo.

### Projeto

30. `cargo test --workspace` passa no macOS ARM64. `cargo check --workspace --no-default-features --target x86_64-pc-windows-msvc` passa. O CI compila e testa em macOS, Linux e Windows e entrega `fetchrush.exe` e `fetchrush-app.exe` como artefatos (só conta como provado depois de rodar no GitHub).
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

- Servidor sem `Range` ou sem validador forte não permite retomada nem trechos. O Fetchrush avisa e baixa em fluxo único.
- Servidor que anuncia um tamanho menor que o real em resposta 200 não é detectável pelo HTTP: o arquivo sai do tamanho anunciado.
- Servidor que não informa o tamanho e encerra o corpo fechando a conexão: um corte no meio é igual ao fim. O Fetchrush conclui e avisa que o tamanho não foi informado.
- Servidor que ignora `Range` e corta a conexão toda vez não tem saída: depois de 5 reinícios o Fetchrush para com erro.
- Com "assumir downloads" ligado, se o servidor aceita o primeiro pedido do Fetchrush e recusa os seguintes, o navegador já foi cancelado: a pessoa repete o download pelo navegador.
- Em disco que não aceita link (exFAT, FAT32), a troca do `.fetchrush` pelo nome final tem uma janela de milésimos em que outro programa pode criar o mesmo nome e ser sobrescrito.
- Disco externo desligado cuja pasta de montagem continua existindo vazia (comum no Linux, com `/mnt/disco`): se o destino é a própria pasta de montagem, o Fetchrush vê a pasta sem o `.fetchrush`, entende que ele foi apagado e recomeça do zero. Com o destino numa subpasta do disco, ele para com erro e continua quando o disco volta.
- Duas pastas de dados (outro `FETCHRUSH_DIR` ou outro usuário do computador) não veem os diários uma da outra. Se as duas baixam para a mesma pasta, o `.fetchrush` de um download é apagado e a outra cria ali um de mesmo nome e tamanho, a retomada do primeiro toma esse arquivo pelo seu, e o resultado sai misturado. Com uma pasta de dados só, o segundo download sai com outro nome.
- Com limite de velocidade baixo, os bytes chegam em saltos: a biblioteca de rede entrega blocos de até 400 KiB, e cada conexão espera a vez entre um e outro. A média fica no limite. A 16 KiB/s com 8 conexões, uma delas pode passar minutos sem ler, o servidor pode fechá-la, e o Fetchrush pede o resto de novo.
- Servidor que redireciona `arquivo.iso` para `login.html`: o nome termina em `.html`, então a página é salva como `login.html`. O arquivo pedido não aparece com conteúdo errado.
- Download que exige sessão do navegador falha na v1 (sem cookies).
