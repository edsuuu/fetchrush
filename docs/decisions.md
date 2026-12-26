# Fetchrush: decisões

Tomadas sem aprovação humana, em 23/12/2026, no planejamento. As decisões técnicas com alternativa e motivo estão em `docs/architecture.md`; aqui ficam os cortes de escopo e o que muda o que o estudo do IDM lista.

| Decisão | Motivo |
|---|---|
| Login por site, cookies do navegador e proxy com senha ficam fora da v1 | A v1 não guarda segredo nenhum, e o chaveiro do sistema não pode ser testado neste Mac sem gravar no chaveiro do dono. Quando entrar, a senha vai para o chaveiro |
| Só validador forte permite trechos e retomada | O pedido do dono é não misturar trechos. ETag fraco e ausência de validador caem em fluxo único |
| HTTP/1.1 apenas | Uma conexão por trecho é o que dá velocidade e o que o servidor de falhas consegue testar |
| Extensão só para navegadores Chromium, carregada à mão | Firefox pede manifesto diferente e esquece a extensão temporária ao fechar. Loja está fora por pedido do dono |
| Extensão fala com o app por HTTP local com token, não por Native Messaging | Native Messaging exige gravar um manifesto no perfil do navegador, e nada pode ser gravado no navegador do dono |
| Token da API em arquivo 0600, não no chaveiro | Não é senha de site. Protege contra página web; processo local do mesmo usuário já pode tudo |
| Sem "tecla para forçar ou evitar" a captura | Um botão "assumir downloads" e o menu de contexto cobrem o caso |
| Agenda só com início, parada e repetição diária ou única | Dias da semana e ação ao terminar não sustentam o objetivo da v1 |
| Sem bandeja, sons, avisos do sistema e início automático | Cada um pede dependência por plataforma e nenhum é critério de aceite |
| Porta padrão da API: 4260 | Fica dentro da faixa reservada a este projeto na máquina compartilhada; é ajustável |
| O vídeo da v1 é a interface real renderizada fora da tela | A gravação de tela está negada neste Mac. A legenda do vídeo diz isso |
| Protótipos do planejamento não entram no repositório | Os resultados estão em `docs/architecture.md`; o código era descartável |

## Revisão do plano (23/12/2026)

O primeiro plano foi reprovado com 16 pontos: 5 que bloqueavam e 11 menores. Cada um foi conferido contra os documentos e, onde dava, contra o código das dependências e o Chrome instalado. **Os 16 procedem e nenhum foi rejeitado.** As correções estão em `docs/goal.md` (critérios 8, 10, 22, 26 e 29 reescritos; 34 a 40 novos), `docs/architecture.md` e `docs/plan.md`. O plano continua com nove tarefas; a T1 subiu para effort xhigh porque recebeu o que impede arquivo errado e download sem fim.

| Ponto | O que mudou |
|---|---|
| Resposta sem tamanho, arquivo pequeno e de 0 byte | Fluxo único sem tamanho, `clamp(N / 1 MiB, 1, conexões)`, 416 repetido sem `Range`. Critério 34 |
| Trechos em espelhos diferentes | Trechos presos à URL final da sonda, guardada no diário. Critério 35 |
| Fluxo único que nunca para | Progresso pela maior posição alcançada e teto de 5 reinícios. Critério 36 |
| Conexão muda | 15 s para conectar e 30 s de silêncio. Critério 37 |
| "Assumir downloads" deixava a pessoa sem arquivo | Sonda antes do 201, desligado de fábrica, erro para página HTML. Critérios 26 e 29 |
| Extensão em Chrome de verdade | Teste na T6 com o Chrome instalado, sem janela, em perfil temporário. Saiu dos bloqueios. Refeito na revisão, indo além do que o revisor testou: a extensão de prova carregou, viu o download com o tamanho e cancelou (resultado em `docs/architecture.md`, protótipos) |
| Feature `tls` fora do `fetchrush-faults` | Declarada também lá; check de Windows com `--workspace` desde a T2 |
| `rename` sobrescreve | `hard_link` e apagar o `.fetchrush`. Critério 10 |
| Morte entre o nome final e o estado | Fase `finishing` no diário. Critério 38 |
| `Last-Modified` como validador forte | Só com `Date` pelo menos 1 s depois. Critério 8 |
| CLI com a trava ocupada | Código 3 e uma linha de instrução. Critério 39 |
| Porta 4260 em dois usos | API em 4260, demonstração em 4269, testes de 4261 a 4268 |
| `Cargo.lock` mexido por tarefas paralelas | A T1 declara nos membros tudo o que será usado; prova com `--all-targets --locked` |
| `Content-Encoding` em arquivo já comprimido | Aceito quando o nome tem a extensão da compressão. Critério 40 |
| Nome do arquivo em caixa alta | Grafia real no painel de detalhe |
| Quadro de 16 ms medido em depuração | Medido em `--release`, mediana de 100 quadros, número gravado. Critério 22 |

Onde a correção adotada difere da sugerida, e por quê:

| Assunto | Sugerido | Adotado e motivo |
|---|---|---|
| Tempo sem receber byte | Fixar o valor; cuidar da espera por ficha | Relógio próprio (`tokio::time::timeout` em cada leitura) em vez do `read_timeout` do `reqwest`. Conferido no código da 0.13.5: o relógio dele é rearmado ao fim de cada leitura e continua correndo até a próxima, então a espera por ficha contaria como silêncio |
| Página HTML | Erro se a extensão do nome não for de página | Nome sem extensão também dá erro. Quem pede `https://site/download?id=5` e recebe HTML recebeu uma página de login ou de erro; baixar site está fora da v1 |
| `Content-Encoding` | `gzip` com `.gz` e `.tgz`, `br`, `zstd` | Mais `x-gzip`, que é o que o `AddEncoding x-gzip .gz .tgz` do Apache manda |
| Morte na finalização | Incluir uma morte nesse ponto | O teste monta no disco os três estados que uma morte deixa. Acertar um SIGKILL numa janela de microssegundos seria sorte, e o teste passaria sem testar |
| De quem é o nome final depois da morte | Não dito | Conferência pelo tamanho, sem comparar inode (não há jeito portátil na biblioteca padrão). Teto: se outro programa criar o mesmo nome com o mesmo tamanho na janela, o Fetchrush aponta para o arquivo dele. Nada é sobrescrito nem perdido |
| Sonda do "assumir" | 2xx só com o tamanho visto pelo navegador | Igual, com 422 nos outros casos e prazo de 10 s. O download aceito refaz a sonda pelo fluxo normal; se o servidor aceitar a primeira e recusar a segunda, o navegador já foi cancelado. Fica como limite em "O que depende de terceiros" |
| Retomada com URL final morta | Refazer pela original | Igual. Se a original levar a um espelho com validador diferente, recomeça do zero: não há como provar que é o mesmo arquivo |
| CLI com trava ocupada | `download` e `remove` com erro | `serve` também. `remove` não ganhou rota na API: a v1 remove pela janela ou com a outra instância fechada |
| Quadro de 16 ms | Gravar o número | Grava e falha acima de 16 ms de mediana. O que se mede é o passo do egui sem placa de vídeo, e isso está escrito |

## T1: motor e CLI (23/12/2026)

| Assunto | Decisão e motivo |
|---|---|
| `rust-toolchain.toml` | `stable`, com `rust-version = "1.97.1"` no `Cargo.toml`. Neste Mac o `stable` é a 1.97.1; escrever o número no arquivo faria o rustup baixar e instalar outra toolchain, o que as regras do programa não permitem. O CI pode fixar 1.97.1 |
| Módulo `download` | Não estava na lista da T1. Junta os passos 2 a 9 de um download (sonda, trechos ou fluxo único, recomeço, retomada). O `service` da T3 chama `fetchrush_engine::download` e cuida só de filas, estado e trava |
| Quem apaga o diário | `download` conclui e deixa o diário em `finishing`. Quem chama registra a conclusão e só então chama `Journal::delete`. Se o motor apagasse, uma morte antes de o `state.json` ser gravado baixaria tudo de novo |
| Diário antes do `.fetchrush` | O nome vai para o diário e só depois o `.fetchrush` é criado. Na ordem inversa, uma morte entre os dois deixaria um `.fetchrush` que ninguém conhece |
| Pasta de destino fora do ar | Erro, com o diário mantido, em vez de recomeçar do zero. O Fetchrush não tem como saber se a pasta foi apagada ou se o disco foi desligado, e errar para o lado do erro custa um `mkdir`; para o outro, custa o download. A mensagem diz as duas saídas. O diário só é apagado depois de conferir que a pasta está lá |
| O que conta como arquivo ausente | Só `NotFound`. Permissão negada, limite de arquivos abertos ou falha de leitura, no `.fetchrush` ou no diário, viram erro: antes, qualquer falha ao abrir jogava o progresso fora. `Journal::read` passou a devolver `io::Result<Option<_>>` |
| De quem é um `.fetchrush` | Do diário que reservou o nome, esteja o arquivo lá ou não. Antes valiam só o nome e o tamanho no disco: apagado o `.fetchrush` de um download, outro de mesmo nome e tamanho ocupava o lugar, e a retomada do primeiro escrevia por cima e concluía com um arquivo misturado. Custo: enquanto o diário do primeiro existir, o segundo sai como `nome (1).ext`, mesmo com a pasta vazia. Tomar o nome de volta exigiria apagar o diário de outro download, que pode estar começando naquele instante |
| Marca de identidade no `.fetchrush` | Não. Fecharia também o caso de duas pastas de dados sobre a mesma pasta de destino, mas a biblioteca padrão não tem inode nem atributo estendido em todos os sistemas, a data de criação muda em exFAT e se repete no Windows, e uma marca no fim do arquivo teria de sair antes do nome final. O caso está em `docs/goal.md`, como limite |
| O que o diário tem a mais | Endereço original, pasta, nome, número do `nome (1)` e avisos. A CLI acha o diário pelo endereço e pela pasta até a T3 trazer o `state.json` |
| Gravação a cada 1 s | Conferida a cada bloco escrito, sem relógio à parte. Com o servidor mudo, até 1 s de dados já escritos fica fora do diário: a mesma perda máxima de um relógio |
| Mapa no fluxo único | É o mesmo `Map`, com um trecho só e, sem tamanho, fim em aberto até o servidor encerrar. O escritor e a foto não têm dois caminhos |
| Duas posições por trecho | `received` (rede) e `position` (disco). O pedido seguinte e o descarte do excedente usam a primeira; o diário e a tela, a segunda. A divisão da T2 precisa cortar a partir de `received` |
| Resposta 206 sem o validador guardado | Conta como mudança. A RFC deixa o servidor omitir o `Last-Modified` quando há `If-Range`, mas aí não há como provar que é o mesmo arquivo. Depois de 3 recomeços, fluxo único |
| Motivo do erro no fluxo único | Se o servidor informou o tamanho e todas as tentativas pararam no mesmo byte: "entregou menos do que anunciou". Nos outros casos, o motivo da última falha. Um servidor que corta sempre em 300 KiB cai no primeiro: visto daqui, é igual a mentir o tamanho |
| Redirecionamento na URL final | Os pedidos depois da sonda não seguem redirecionamento. URL final que passou a redirecionar conta como morta, e a retomada volta à original |
| `domain/name.rs` já na T1 | Mínimo: fim da URL reduzido a um componente e a 200 bytes. Gravar com um nome sem tratar, mesmo por uma tarefa, deixaria `..%2F` sair da pasta. `Content-Disposition`, nomes reservados do Windows e categorias são da T2 |
| Usuário e senha na URL | Recusados já na T1, porque o endereço vai para o diário e senha não vai para arquivo |
| Ctrl-C | Por enquanto mata o processo, e rodar de novo retoma do diário. A pausa limpa pela CLI é da T3; o motor já tem `Control::pause` |
| Critério 37, limite de velocidade | O balde de fichas é da T2. A T1 prova a mesma regra com a fila do disco lenta: a espera passa do prazo de silêncio e a conexão não cai |
| `rustfmt.toml` | Linha de 120 colunas. Com as 100 do padrão, assinaturas e asserções curtas quebravam em cinco linhas |
| Servidor de exemplo | `fetchrush-faults` também é um binário pequeno: porta, nome, tamanho, taxa, corte e "ignora Range". Mostra o endereço e o SHA-256. É o que a demonstração do README usa |
| Vaga do `fetchrush-faults` | Uma resposta deixa de contar como simultânea antes do último byte, não depois. O cliente que recebe esse byte já abre a próxima conexão, e contar depois acusava duas conexões onde havia uma: o teste do critério 8 falhava de vez em quando |
| Servidor fora do ar | A sonda usa a mesma regra de tentativas dos trechos (0,5 s dobrando até 30 s). Com a conexão recusada, a CLI leva cerca de 1 min para desistir. Quem quer desistir antes usa Ctrl-C |
| Dependências sem uso ainda | `image` no app (`--print`), `chrono`, `getrandom`, `hyper`, `hyper-util`, `http-body-util` e `subtle` no motor, `reqwest` na CLI: declaradas para o `Cargo.lock` não mudar até a T9 |

## T2: velocidade, conexões, nomes e HTTPS (23/12/2026)

| Assunto | Decisão e motivo |
|---|---|
| Quando uma conexão é extra | Quando recebe 429 ou 503 e outra está recebendo naquele momento. Reduzir a cada 429 deixaria o download com uma conexão depois de um instante de servidor fora do ar. As que saem não voltam: tentar de novo é o que o servidor pediu para não fazer |
| Conexão que espera o `Retry-After` | O trecho dela pode ser assumido, mas só quando não resta trecho parado nem o que dividir. Fazer a conexão desistir assim que outra recebesse resolveria a parada, mas deixaria o download com uma conexão depois de um instante de servidor fora do ar. Do jeito adotado, quem assume é uma conexão que ia sair, e o total não cai. Vale para qualquer espera, não só 429 e 503 |
| Reserva de quem é cancelado | Devolvida no `Drop`. Devolver como crédito geral soltava de uma vez quem estava na frente da fila: ao pausar um de dois downloads com limite de 256 KiB/s, o outro chegou a 12,7 vezes o limite no primeiro segundo e a 1,27 na média de 10 s. Por isso o balde guarda as desistências e só adianta quem vem depois |
| Conexão que esgota as tentativas | Também solta o trecho se outra está recebendo, em vez de derrubar o download inteiro. Cada troca tira uma conexão, então isso acaba |
| Reservar fichas antes de ler | A primeira versão cobrava depois de receber, e cada conexão ficava com um bloco sem pagar: com 16 conexões e limite de 1 MiB/s, a média medida em 10 s foi 1,6 MiB/s. Reservar o tamanho do bloco anterior ainda deu 1,17, porque o bloco cresce. Reserva-se o maior possível e devolve-se a sobra |
| Limite no `Control`, não no `Request` | Ele muda com o download andando, como a pausa. `Control::with_global_limit` divide um `Limit` entre downloads; `control.limit()` é só daquele |
| Certificado recusado | Erro na primeira tentativa. Insistir com os prazos do produto levava mais de um minuto para dar a mesma resposta. Reconhecido pelo tipo do erro (`InvalidData` ao conectar), não pelo texto |
| `--ca` | Soma às autoridades do sistema. Arquivo que não existe ou sem certificado é erro antes de usar a rede. Não há opção para aceitar qualquer certificado |
| Redirecionamento para endereço com senha | Recusado, como o digitado: a URL final vai para o diário, e senha não vai para arquivo |
| Página HTML ou compressão no meio do download | Conferidas em toda resposta com corpo, não só na sonda. Fecha o caso deixado pela T1, em que uma página com 200 na retomada passava por mudança do arquivo e apagava o progresso |
| Ponto no começo do nome | Vira `_`. Com a pasta do usuário como destino, um servidor poderia criar `.zshenv` |
| Nome com mais de 200 bytes | Perde o meio e mantém a extensão, que decide a categoria |
| Categorias | O motor recebe a lista no `Request` e escolhe a pasta depois da sonda, porque o nome pode vir do `Content-Disposition`. Lista vazia quer dizer que a pessoa escolheu a pasta. A pasta da categoria pode ser relativa à padrão ou um caminho completo. Guardar e editar é da T3 |
| Categorias prontas | Compactados, Documentos, Música, Programas e Vídeos. `.iso` e `.img` ficam em Programas |
| Largar uma resposta no meio | A conexão espera 50 ms antes de pedir o próximo trecho. Quem fecha o socket é outra tarefa do `hyper`, e sem a pausa o servidor via uma conexão a mais: o teste falhou em 5 de 40 execuções isoladas e em 11 de 175 com sete cópias ao mesmo tempo. Com um servidor que aceita só as 8 configuradas, houve um 429 em 10 de 40 downloads, e cada um dispensa uma conexão. Com 10, 20 ou 50 ms, 0 de 175 (carga do Mac entre 14 e 25). Ficou 50 ms, pela folga. A pausa não é garantia: o `reqwest` não avisa quando o socket fecha. A garantia exigiria abrir as conexões direto pelo `hyper`, com TLS e certificados por conta do Fetchrush |
| `Mode::extra_headers` no `fetchrush-faults` | Uma lista de cabeçalhos a mais cobre `Content-Type`, `Content-Disposition` e `Content-Encoding`, em vez de um campo para cada |
| Certificado do teste | Vale 30 dias e é feito na hora. O macOS recusa certificado de servidor com mais de 825 dias, e o padrão do `rcgen` passa disso |

## T3: serviço e linha de comando (23/12/2026)

| Assunto | Decisão e motivo |
|---|---|
| Quem faz o serviço andar | Quem o usa chama `step` (ou `step_at`, com a hora) a cada fração de segundo. Sem tarefa de fundo, o teste da agenda passa o relógio que quiser e não há duas fontes de hora |
| Com fila e sem fila | Sem fila, o download começa na hora: é o `fetchrush download` e o "começar agora" da janela. `add` vai para a fila "Principal", que nasce ligada, com 3 por vez |
| `fetchrush download` | Cuida só dos endereços pedidos, um por vez. O que está pendente nas filas não começa junto. Um que falha não impede os seguintes, e o código de saída é 1 |
| Rodar `download` de novo | Continua o item de mesmo endereço e pasta que não terminou. Se ele estava numa fila, sai dela |
| Repetir um `download` de vários endereços | Se algum deles parou no meio (Ctrl-C, erro ou morte do processo), o que já está inteiro na pasta não é baixado de novo: só aparece o caminho. Inteiro quer dizer mesmo endereço, mesma pasta e arquivo no lugar com o tamanho registrado; o conteúdo não é conferido. Com nada pendente, é um pedido novo e sai `nome (1).ext`, como com um endereço só. A outra saída, dizer no Ctrl-C quais faltam, não serviria para o lote que falhou nem para quem repete o comando do histórico |
| Ctrl-C quando o arquivo acabou de ficar pronto | Se era o último, o código é 0, porque não falta nada. Se não era, o seguinte entra na lista como pausado, para a repetição saber que o lote parou ali |
| `--connections` | Sem a opção, vale o número dos ajustes, o mesmo da janela |
| Argumento errado | Uma linha `erro: ...; veja fetchrush --help`, código 2. A ajuda sai em português (ver "Ajuda em português"). No `download` e no `add`, um endereço malformado recusa o comando inteiro, antes de qualquer download |
| Saída fechada por quem lê | A linha de comando não usa `println!` nem `eprintln!` (o `clippy` recusa): o download segue mesmo com `\| head` |
| Mensagem com a trava ocupada | Igual para todos os comandos e sem sugerir `fetchrush add`, que enquanto não há API também sai com código 3. A sugestão entra com a API (T6) |
| Ctrl-C | No `download`, o download fica "pausado" e o código é 130. No `serve`, o que estava andando fica "na fila", volta sozinho na próxima abertura e o código é 0; com `--until-done`, 130. `SIGTERM` não é tratado: mata o processo e o diário retoma |
| Agenda | Só age quando a janela muda, para não desfazer o que a pessoa ligou ou parou à mão. Ao abrir: dentro da janela liga; fora, com hora de parada, desliga. Sem parada, a janela vai até o fim do dia. A de data única é apagada depois de passar |
| Morte ao finalizar | Concluída na abertura do serviço, sem esperar a fila. Por isso o `list` também pode gravar |
| `state.json` ilegível | Renomeado para `state.json.corrupt` (depois `.1`, `.2`) e usado o `.bak`. Formato mais novo que o do programa é recusado sem tocar no arquivo |
| `remove` sem `--delete-partial` | O `.fetchrush` fica na pasta, mas o diário sai: ele não retoma mais |
| Remover uma fila | Os downloads vão para a "Principal". Os de uma fila parada chegam pausados, para não começarem sozinhos |
| Ajustes | Já guardam tema, reduzir movimento e porta da API, para a janela e a API não mexerem no formato |
| Velocidade e tempo restante | Não estão na foto do serviço: a janela calcula pelo avanço de `baixados` |
| `Cargo.lock` | O `chrono` ganhou a feature `serde`, para guardar a agenda. Nenhum pacote novo |
| Fora da lista de arquivos da T3 | `download.rs` passou a informar a pasta real na foto, `probe.rs` recusa endereço com mais de 8 KiB (a arquitetura pedia e não havia) |

## T5: janela (23/12/2026)

| Assunto | Decisão e motivo |
|---|---|
| Fontes de outros alfabetos | O `eframe` ganhou a feature `system_fonts`: nome em japonês ou árabe usa a fonte do sistema. São 9 pacotes a mais no `Cargo.lock`, resolvidos sem rede |
| `egui_extras` | Saiu. A lista usa `ScrollArea::show_rows`, que já desenha só as linhas à vista |
| Fontes do projeto | Copiadas de pacotes oficiais que já estavam no Mac, com licença e SHA-256 em `assets/README.md`. Do Big Shoulders, só o peso 800 |
| Nome do arquivo | Sempre na grafia do disco, também no título do detalhe. Caixa alta só no título dos diálogos |
| Cor da barra | Laranja andando, cinza parado, verde e sem cortes quando concluiu. O trilho escuro foi de `#2A2A2A` para `#363636`, para o contraste com o fundo da linha |
| Tamanho desconhecido | Faixa que anda, sem porcentagem: no lugar dela aparecem os bytes baixados |
| Estado de cada conexão | Vem do avanço do trecho nos últimos 3 s: velocidade ou "esperando". O motor não informa a conexão, e mudar o motor é de outra tarefa |
| Motor em outra thread | Disco e rede não travam a janela. Ela manda pedidos e lê o último quadro |
| "Começar agora" | É o padrão do formulário e continua o mesmo endereço pendente. A outra opção espera a vez na fila Principal |
| Remover | O foco abre em Cancelar e a caixa de apagar o parcial vem desmarcada. O arquivo concluído nunca é apagado pela janela |
| Abrir pasta | No macOS, `open -R`: só mostra. `open` sem `-R` executaria um arquivo que veio da rede |
| Filtro "Ativos" | Junta conectando e baixando |
| Controles que faltam | Iniciar e parar fila, ajustes, lote e agenda são da T7. Não há botão sem função |
| Pausar, retomar ou remover milhares | O serviço grava o `state.json` uma vez por item. Com milhares selecionados fica lento, sem travar a janela |
| Medida do quadro | `docs/evidence/frame.json` conta eventos, tela e malha na CPU, com 5.000 itens. O desenho na placa de vídeo não entra |
| `--print` | A janela grava o que ela mesma desenhou, sem capturar a tela do Mac |

## T4: caos, propriedades e medições (23/12/2026)

Nenhum defeito do motor apareceu, e nenhum arquivo de `src` mudou nesta tarefa.

| Assunto | Decisão e motivo |
|---|---|
| 30 sementes | Fixas, para a falha se repetir. A cada cinco, o caso perigoso é montado sem sorteio (arquivo muda sem mudar de tamanho e o servidor ignora `If-Range`): sorteando, ele não aparecia, e o caos passava sem o validador ser comparado. Corpo que acaba no fechamento não é combinado com corte, que ali é o fim do arquivo (limite de `docs/goal.md`) |
| O que é lento | O caos (13 s) e as 20 mortes (cerca de 50 s) são `#[ignore]`. Rodam com `-- --include-ignored`, que o CI também deve usar. A suíte rápida segue perto de 1 min e meio, 33 s deles em `network.rs` |
| Critério 7 | A retomada é conferida pelos intervalos: nenhum pedido toca no que o diário garantia. A soma dos pedidos não serve, porque a divisão dinâmica pede o mesmo trecho por duas conexões |
| Morte gravando o `state.json` | O processo é morto quando o `.tmp` aparece ou o arquivo muda de tamanho, numa lista de 1.000 itens. Os estados que o sinal raramente acerta (provisório pela metade, janela entre os dois `rename`) são montados no disco |
| Cada regra é necessária | `python3 bin/regras.py` tira cada regra I1 a I9 numa cópia e grava em `docs/evidence/rules.json` o teste que falhou. Fica de fora a metade da I1 que pede `sync_data` antes do diário: só queda de energia mostraria, e não foi testada |
| `ContentRange::InicioErrado` | Só o início mente; o fim nunca passa do total. Passando, o último trecho era recusado como cabeçalho incoerente, e o teste 06b passava sem a conferência do início em parte das vezes |
| Medição | 32 MiB, 1 MiB/s por conexão, binários em release. O traço do site é o do próprio download de 8 conexões medido |
| `rustc` 1.97.1 | Com `async closure` em teste, o compilador caiu (ICE do incremental) depois de editar o motor. Os testes usam `async fn`, e `bin/regras.py` compila sem incremental |

## T6: API local e extensão (23/12/2026)

| Assunto | Decisão e motivo |
|---|---|
| Vários endereços numa chamada | O corpo aceita `url` ou `urls`. Com a pasta ocupada, `fetchrush add A B` continua entrando tudo ou nada, como sem a API. O teto de 64 KiB vale para a lista: acima dele sai "erro: corpo acima de 64 KiB" e nada entra |
| Resposta do 201 | `{"ids": [...]}`. A extensão só cancela o navegador com 201: outro programa na porta que responda 200 não basta |
| Campo desconhecido no corpo | 400. Um `take_over` escrito errado viraria um 201 sem sonda, e o navegador seria cancelado |
| Fila com `take_over` | Sem fila: começa na hora. Numa fila parada ou fora do horário, a pessoa ficaria sem o arquivo que o navegador deixou de baixar. Sem `take_over` e sem fila, vai para a "Principal" |
| Porta de quem está no ar | A API grava `api.port` e apaga ao fechar. Quem toma a trava também apaga: porta de um processo morto não recebe o token. Assim a CLI acha a porta mesmo com `--port`, sem ler o `state.json` dos outros |
| `fetchrush serve --no-api` | Opção nova. Os testes das filas não podem ocupar a 4260, que é a porta do produto |
| Porta ocupada no `serve` | Avisa e segue com as filas, como o aplicativo |
| Token | Aparece só o caminho do arquivo, nunca o valor |
| `add` e `list` com API que recusa o token | Código 3, como API muda: quem está na porta não é a instância desta pasta |
| Proxy do sistema | A CLI não usa proxy para falar com a API, para o token não sair do computador |
| Prazo da sonda do `take_over` | `Timings::sonda_do_assumir`, 10 s. A extensão espera até 15 s |
| Sem aviso do sistema na extensão | O resultado aparece no selo do ícone (`ok` ou `!`) e nas opções. `notifications` pediria mais uma permissão |
| Clique no ícone | Abre as opções, com o último aviso escrito: a dica do ícone não é lida por todo leitor de tela |
| Menu de contexto no Chrome de verdade | Não testado: não há como clicar nele sem janela. Coberto pelo `chrome` simulado contra a API real |
| Fora da lista de arquivos da T6 | `service.rs` (apagar `api.port` e dois acessos internos), `domain/state.rs` (o prazo da sonda), `crates/cli/src/remote.rs` (o cliente da API) e `crates/cli/tests/cli.rs` (mensagem nova com a pasta ocupada e `--no-api`) |

## T7: aplicativo completo (23/12/2026)

| Tema | Decisão |
| --- | --- |
| Filas, categorias e ajustes | Diálogos sobre a lista, não telas à parte: a lista continua sendo o centro. Botões na barra (só ícone abaixo de 1000 px); Cmd/Ctrl+vírgula abre os ajustes |
| Lote colado | O mesmo campo de "Adicionar", um endereço por linha. Enter confirma e Shift+Enter abre linha. Linha inválida fica marcada, com número e motivo, e o botão desliga até corrigir ou apagar |
| Fila do lote | Vários entram sempre numa fila (a "Principal", se nada for escolhido). "Começar agora" só para um: centenas de downloads juntos abririam centenas de conexões |
| Colar na lista | Abre o formulário se alguma linha começa com `http://` ou `https://` |
| Regra do endereço | `address_refused` virou público no motor: a tela aponta a linha com a mesma regra que o motor aplica |
| Nome da fila | Não muda depois de criada (o motor usa o nome como chave). Nome repetido numa fila nova é recusado na tela, porque `save_queue` substituiria a outra |
| Fila parada | Ícone de pausa e "(parada)" no nome: a cor não é o único sinal |
| Horário e limite | Texto `HH:MM` e `DD/MM/AAAA`; parada opcional. Limite em KiB/s, vazio é sem limite |
| Token | A tela mostra só os 4 últimos caracteres e tem "Copiar token": assim ele não sai em imagem, vídeo nem compartilhamento de tela |
| Porta ocupada | Aviso no rodapé e nos ajustes, e os downloads seguem. O app não insiste sozinho: salvar os ajustes tenta de novo |
| Segunda instância | A janela diz "O Fetchrush já está aberto" e tem "Fechar", em vez de sumir sem explicar |
| API nos testes | `Window::open` ganhou `with_api`: só o `main.rs` abre a porta do produto. Os testes da porta usam 4261 a 4268 |
| Diálogo em janela baixa | O corpo rola e os botões ficam fixos. O formulário só rola sozinho até o campo alcançado por Tab, para não esconder o começo ao abrir |
| Roteiro em vídeo | 4 quadros por segundo, com legenda que traz o relógio e diz que a interface é renderizada fora da tela. Com o Mac carregado, o vídeo sai mais rápido que o relógio. O prazo de silêncio é de 12 s (no produto, 30 s), para a conexão muda não parar o vídeo |
| Fora da lista de arquivos da T7 | `bridge.rs`, `window.rs`, `screens/{mod,dialog}.rs`, `icons.rs`, `.gitignore` (sobras da comparação de imagens) e, no motor, `lib.rs` e `probe.rs` (a regra do endereço) |
| Enter nos diálogos | O campo de uma linha não solta o foco no Enter, e uma só regra (`enter_on_the_form`) confirma adicionar, ajustes, filas e categorias. Com o foco num botão, Enter aperta o botão |
| Salvar uma fila | A agenda só volta a valer do começo quando ela muda. "Só num dia" com a janela já encerrada é recusada pelo serviço, para não parar a fila e sumir |
| Foco nos diálogos | Vai para "Cancelar" ou "Fechar" só na abertura. Depois de um clique, o foco fica vazio e o Enter confirma o formulário; o Tab recomeça do primeiro controle do diálogo e não sai dele. Em "Remover da lista?", o Enter sem foco não faz nada |

## T8: site, README, comunidade e CI (23/12/2026)

| Tema | Decisão |
| --- | --- |
| Primeira dobra | A barra de 8 conexões repete `trace.json`; a de 1 conexão avança por igual até o tempo medido. O gravado e o simulado são ditos na própria página |
| Controle do tempo | Passo de 0,01 s, a precisão da medida: com 0,05 ele parava em 32,45 e nunca chegava ao fim |
| Print do app | `site/images/window.png` é gravado por `sh bin/print-window.sh site/images/window.png`. Refazer quando a janela mudar |
| Navegadores | A página cita só o Chrome, o único em que a extensão foi testada. Edge e Brave não foram abertos |
| Começar | A página usa o servidor de exemplo, como o README: um endereço inventado falharia para quem copiasse |
| `.exe` e outros binários | Saem como artefato do CI, um por sistema. Sem release nem instalador na v1 |
| Extensão no Chrome, no CI | Pulada no Windows, onde o Chrome não recebe o protocolo pelo cano do Node |
| Imagens de referência | `tests/images.rs` só compila no macOS: o desenho muda entre sistemas |
| Antes de publicar | Linux e Windows passam em `cargo clippy --all-targets --no-default-features` cruzado. Com TLS e rodando, só o CI dirá |
| Relato de segurança | Usa o "Report a vulnerability" do GitHub, que o dono precisa ligar no repositório |
| Demonstração do design system | `docs/design-system.html`, sobre o mesmo `site/style.css` |

## T9: validação e mídias (23/12/2026)

| Ponto | Decisão |
|---|---|
| Onde as mídias entram | O print da janela passou a seguir o tema (`media/window-*.png`), o vídeo foi para "Quando o download dá errado" e as quatro telas para a seção do aplicativo. O plano não listava `site/index.html` na T9, mas pedia as mídias conferidas na página |
| `qa/capturar.mjs` | Passou a tocar o vídeo, a exigir que a página carregue tudo o que está em `site/media/` e a contar o vídeo como uma parada do Tab |
| Telas de Filas, Categorias, Ajustes e Adicionar | `--print` só fotografa a janela inicial. As quatro saíram da interface e do motor reais, renderizadas fora da tela por um teste temporário que não ficou no repositório |
| `images/window.png` | Continua no repositório, porque o README a usa |
| Critério 30 | "não testado" até o CI rodar, mesmo com a parte local passando |
| Defeitos achados | Relatados em `docs/validation.md`, "Para o dev". Nenhum foi corrigido pelo QA |

## Correções da validação final (23/12/2026)

| Ponto | Decisão e motivo |
|---|---|
| Queda de rede longa | Na lista, falha que passa com o tempo devolve o download para a fila com espera, em vez de "erro" para sempre. Vale para todo item da lista, com fila ou "começar agora": a queda é a mesma para os dois |
| O que passa com o tempo | Rede, silêncio, 408, 429 e 5xx. O corte de servidor que não retoma fica de fora: cada volta baixaria o arquivo inteiro de novo, e o critério 36 pede "erro" |
| Por que há um fim | Endereço com erro de digitação e servidor extinto dão a mesma falha que a rede caída. São 240 voltas sem nenhum byte novo, com espera de 30 s a 5 min: cerca de um dia. Enquanto isso, o motivo aparece na lista, e a vaga fica para os outros |
| `serve --until-done` | Espera junto: quem o usa quer os arquivos. Um servidor morto segura o comando por cerca de um dia; o aviso sai na primeira queda e Ctrl-C encerra |
| `fetchrush download` | Continua desistindo depois das tentativas do download: há alguém ou um script esperando o código de saída, e rodar de novo retoma |
| `add` do que está com erro | Reativa o mesmo item, como o `download` já fazia, em vez de baixar outra cópia. O que está na fila, pausado ou concluído não muda |
| Pedido que nem chega a sair | Falha ao montar o pedido ou ao seguir o redirecionamento deixou de ser `Error::Network`: esperar não a resolve |
| Porta dos testes | Prazo de 2 min para conseguir uma, e a suíte da API toma a do servidor antes das outras: ninguém mais segura uma porta esperando a segunda |
| `bin/print-window.sh` | Espera o servidor escrever o endereço, o que só acontece depois de a porta abrir, em vez de aceitar qualquer resposta nela |
| `qa/capturar.mjs` | Trocou o Chrome instalado pelos três navegadores do Playwright. Só grava imagem com `--gravar`, para o CI e quem confere não sujarem o repositório |
| Firefox do Playwright neste Mac | Não abria por procurar o perfil do usuário. O roteiro dá a ele uma casa temporária, o que também o separa do perfil de quem roda. No Linux do CI isso não é preciso |
| Alvo de 24 px | Link no meio de um parágrafo fica de fora, a exceção da WCAG 2.5.8. Teclado é conferido só no Chromium: no macOS, o Tab do WebKit pula links por ajuste do sistema |

## Nome novo, código em inglês e uma linguagem por projeto (24/12/2026)

As seções acima foram escritas quando o projeto se chamava Puxa. Os nomes de arquivos, comandos e identificadores dentro delas foram atualizados para os de hoje; o que elas citam em `bin/`, `qa/capturar.mjs` e nos testes em `node --test` virou `cargo xtask` e Playwright.

| Decisão | Motivo |
|---|---|
| O projeto se chama Fetchrush em tudo: crates, comandos, pasta de dados, variável `FETCHRUSH_DIR`, extensão, página e imagens | Escolha do dono |
| Nada do formato antigo é lido: `.puxa` virou `.fetchrush`, `estado.json` virou `state.json`, `diarios/` virou `journals/`, e as chaves e os estados do JSON e da API foram para o inglês | O projeto nunca foi publicado. Ler os dois formatos seria código para arquivo que não existe |
| Comandos: `baixar` virou `download`, `adicionar` `add`, `lista` `list`, `remover` `remove`, `servir` `serve`. Opções: `--conexoes` virou `--connections`, `--limite` `--limit`, `--fila` `--queue`, `--pasta` `--folder`, `--apagar-parcial` `--delete-partial`, `--porta` `--port`, `--sem-api` `--no-api`, `--ate-concluir` `--until-done` | Comando e opção são código. A ajuda, as mensagens e os erros continuam em português |
| Categorias, fila e pastas que a pessoa vê seguem em português ("Principal", "Compactados") | São texto de tela |
| Arquivos de `docs/` com nome em inglês: `architecture.md`, `decisions.md`, `goal.md`, `plan.md`, `first-tasks.md`, `validation.md` | Nome de arquivo é código; o texto continua em português |
| `bin/regras.py`, `bin/medir.sh` e `bin/print-janela.sh` viraram `cargo xtask rules`, `measure` e `capture`, na crate `crates/xtask` | O projeto é em Rust. A crate usa o motor e o servidor de falhas direto, sem analisar a saída de texto deles, e não entra no que a pessoa instala |
| `qa/capturar.mjs` e os testes da extensão viraram testes TypeScript no Playwright, todos em `qa/` | Página e extensão se testam no navegador. A extensão agora roda no Chromium do Playwright, em vez do Chrome instalado, e por isso também no CI de Windows |
| `converter.swift` saiu | Rodou uma vez para converter as fontes, que estão no repositório com a soma. `assets/README.md` diz como refazer |
| As quatro telas da página são cópias das imagens conferidas por `crates/app/tests/images.rs`, com lista de exemplo | Antes vinham de um teste descartável, que ninguém conseguia repetir. `cargo xtask capture` copia |
| O README mostra `site/media/window-dark.png` | Eram três cópias da mesma foto da janela |
| Portas dos testes de 4751 a 4758 e da demonstração em 4759 | Faixa nova deste projeto. A API do produto continua em 4260 |

### Estado "baixando" sem nada chegando

A lista dizia "baixando" por mais de um minuto depois de a rede cair: o estado só mudava quando as 8 tentativas acabavam, ou depois de 30 s de silêncio por conexão. Agora o motor sabe, trecho a trecho, se chega byte, e o download só está "baixando" enquanto algum trecho recebe.

| Decisão | Motivo |
|---|---|
| Sem nenhum trecho recebendo, o estado é "conectando", com o progresso à vista e "esperando o servidor responder" no detalhe | É o que está acontecendo. Um estado novo obrigaria a lista, os filtros, a API e a CLI a tratar mais um caso |
| Conexão muda conta como parada depois de um sexto do limite de silêncio (5 s dos 30 s) | Menos que isso piscaria com servidor lento. O limite de 30 s, que derruba a conexão, não mudou |
| Espera pela vez no limite de velocidade continua "baixando" | Ali quem segura é o Fetchrush, não a rede |
| O motivo da falha só aparece quando a rodada de tentativas acaba, como antes | Uma queda de meio segundo não deve encher a tela de avisos |

## Plano de fechamento (25/12/2026)

Tomadas no planejamento, sem aprovação humana. O que falta: provar o Ctrl-C no Windows, fechar a passagem para o inglês e o defeito da lista, refazer a página pela ficha do `fetchrush` no `DESIGN.md` do programa e deixar README, validação e imagens em dia.

| Decisão | Opções | Escolha e motivo |
|---|---|---|
| Como rodar o CI sem tocar na `main` | `workflow_dispatch`; abrir PR; gatilho de `push` na branch | `push` em `work/english`. O CI nunca rodou (nenhuma execução no GitHub), a `main` não tem `workflow_dispatch` e PR está proibido. O `push` usa o arquivo da própria branch. O nome da branch saiu do gatilho no último commit dela, em 26/12/2026 |
| Minutos do CI | um workflow só; dois, por caminho | Dois. `ci.yml` (Rust e extensão, Linux e Windows) ignora mudança só em `site/`, `docs/` e `*.md`; `page.yml` (página nos três navegadores) roda só com `site/` ou `qa/`. O Windows é o mais demorado, e a página vai mudar várias vezes |
| Ctrl-C do teste no Windows | PowerShell chamando a API do console; `windows-sys` com `unsafe` no teste; mudar o produto para aceitar outro sinal | PowerShell, como já está em `crates/cli/tests/interrupter/`. Se em três execuções do CI ele não entregar o sinal, entra `windows-sys` só em `dev-dependencies` da CLI. O produto não muda: `tokio::signal::ctrl_c` já é o caminho do Windows |
| Texto de 20 px em coluna de 62 caracteres, como a ficha pede, contra "sem coluna estreita nem texto miúdo" | seguir a ficha ao pé da letra; largura cheia; a letra cresce com a tela | A letra cresce: 20 px é o piso (celular) e chega a 28 px em 1440 e 32 px em 1920, mantendo os 62 caracteres. A coluna passa a ocupar cerca de dois terços da tela, e mídia e prateleira vão na largura toda. A ficha fica fora desta pasta: a diferença está escrita aqui |
| Os links da página gravam arquivo no disco de quem visita? | gerar e salvar 32 MiB de verdade; só mostrar na prateleira | Só mostrar. Nada é salvo nem pedido à rede, e a página diz isso. Salvar 32 MiB sem pedir é falta de educação e exigiria teste de download nos três navegadores |
| Tempos na prateleira | um tempo para cada caso; só os medidos | Só 4,30 s e 32,51 s, de `measurements.json`. Queda de rede e arquivo trocado mostram os estados, sem tempo total: não há medida deles |
| Kanit | baixar do repositório de fontes; pacote `@fontsource/kanit` | O pacote, aberto numa pasta temporária: já traz WOFF2 e a licença OFL. Só os arquivos 700 e 800 itálico entram em `site/fonts/`; nada entra no `package.json` |
| Janela do aplicativo | refazer agora, como a ficha pede; deixar | Fica como está. O pedido desta rodada é a página. A janela em raias, as abas de categoria e a Kanit no aplicativo ficam em aberto, na validação |
| Histórico com `Co-Authored-By` em dois commits | reescrever; deixar | Deixar. Reescrever pede `push --force`, que está proibido |

### CI na branch e Ctrl-C no Windows (etapa 1)

| Decisão | Motivo |
|---|---|
| O Ctrl-C do teste no Windows ficou com o PowerShell. `windows-sys` não entrou | Os quatro testes `criterion_24_ctrl_c_*` passaram no Windows na primeira execução do CI (51869245494) e de novo na segunda (51873239098): das três tentativas combinadas, gastou uma. A etapa inteira gastou três execuções do `ci` e quatro do `page` |
| O PowerShell abre com `-InputFormat None`, e a resposta dele tem prazo de 60 s | Com a entrada num cano, ele mesmo pode ler o pedido antes do roteiro. Sem prazo, um PowerShell mudo prenderia o teste até o fim do job |
| Prazo de 60 min no job `test` e de 30 min no `page` | O padrão do GitHub é de 6 horas, e o minuto de Windows conta em dobro. O job de Windows levou 35 min |
| `page.yml` também roda em PR que mexa na página | O job já rodava em PR dentro do `ci.yml`; sem isso, a mudança de quem contribui ficaria sem teste |
| O teste rola até o vídeo da página antes de tocá-lo | O WebKit do Linux não anda o vídeo que está fora da tela: numa sonda no CI, o mesmo arquivo tocou à vista e ficou em 0 s com 3000 px acima dele. Quem visita clica no vídeo que está vendo; a página não mudou |
| Os testes que contam conexões ao mesmo tempo por HTTPS dão uma taxa ao servidor | Sem taxa, ele entregava a primeira parte inteira ao buffer do sistema antes de a segunda conexão chegar, e a contagem dependia da sorte: `options.rs` contou 1 em vez de 2 no Linux na segunda execução. O critério 27 tinha a mesma falha |

### Ajuda em português (etapa 2)

| Decisão | Motivo |
|---|---|
| Uma função, `in_portuguese`, passa por todos os comandos e troca os títulos, o molde e o `-h` | O `clap` não tem tradução nem repassa o molde aos comandos de dentro. Comando novo já nasce traduzido. Trocar palavras no texto pronto pegaria também o que a pessoa escreveu |
| A linha "Uso:" de cada comando é escrita à mão, com `override_usage` | O `[OPTIONS]` é fixo no `clap`. Quem mudar os argumentos de um comando muda essa linha também |
| O que vai depois da opção também em português: `<PASTA>`, `<N>`, `<TAXA>`, `<ARQUIVO>`, `<NOME>`, `<PORTA>` | É texto de tela, e o README já escrevia assim. O nome da opção continua em inglês, e os erros que citam a opção acompanham |
| O valor padrão vai na descrição ("Sem isto, a pasta atual") | O `[default: .]` é fixo em inglês |
| `fetchrush help` continua existindo | Desligar seria mais curto, mas tiraria um comando que já funcionava |
| A ajuda do `fetchrush-faults` e do `cargo xtask` fica como está | São ferramentas de quem desenvolve |
| A busca de nomes em português é um comando escrito em `docs/validation.md`, e não um teste | Lista de radicais acusa palavra inglesa parecida; num teste, viraria falha à toa |

### Página refeita (etapa 3)

| Decisão | Motivo |
|---|---|
| Os links e a prateleira têm uma função só por trás, `frameAt`, em `site/shelf.js`: recebe o traço, o instante e o que aconteceu (queda, troca, corte) e devolve estado e preenchimentos | Dá para conferir tudo em `node --test qa/shelf.test.ts`, sem navegador. Movimento reduzido é a mesma função no fim do tempo |
| Quinto link, "o servidor entrega menos do que anunciou" | A ficha pede o estado "com erro" no item, e o texto já descrevia o caso. Sem o link, o estado só existiria no design system |
| "Derrubar a rede" e "trocar o arquivo" valem para o download que está andando; sem nenhum, começam um | É o que o texto diz: "no meio do caminho" |
| Dois downloads lado a lado a partir de 1400 px; abaixo disso, o mais novo | Comparar oito conexões com uma é a razão do produto. Em tela menor a barra ficaria curta demais para ler |
| Depois de uma queda ou troca, a prateleira mostra a porcentagem no lugar do tempo | O tempo desses casos não foi medido. As pausas de 1,4 s (caiu) e 1 s (retomando) são só para dar tempo de ler |
| O que falta do trecho é um contorno de 2 px por dentro; a ficha pede "sem borda" | O branco sobre o laranja dá 2,87:1 e não serve de fundo do trecho. Cheio, o trecho é um bloco sem borda, como na ficha |
| Trecho caído em hachura, retomando em listras | A forma distingue os dois sem depender de cor |
| A Kanit não tem algarismos tabulares: com o relógio andando, cada algarismo ocupa uma casa de largura fixa | Conferido na tabela GSUB dos WOFF2. A saída do programa seria a mono do sistema, mas a ficha pede Kanit nos tempos |
| Todo link do texto tem 44 px de toque, com a linha do parágrafo de links mais alta | A regra do programa não isenta link em parágrafo. O teste também acusa um alvo por cima do outro |
| O foco de link no texto é desenhado junto da letra, não em volta dos 44 px | Em volta, o contorno cortaria as linhas vizinhas |
| Sem menu no alto; licença e código entram no texto de "Compilar" | A ficha: os links do texto são a navegação, e o comando é o último link |
| Mudança só no `NOTICE`, no teste da prateleira ou no `page.yml` não dispara o `ci` | Nenhum dos três muda o que ele testa, e cada execução custa perto de 100 minutos da cota |

Kanit: npm `@fontsource/kanit` 6.0.0, recortes `latin` e `latin-ext`, sem alteração. SHA-256:

```
ee9e1899c5da60095f58e5106352141473e939a77a39b74cd4d9740088a4389d  kanit-latin-700-italic.woff2
1b8c76a400cddf2f43580e84c2bb671415fdbfe5d4a0d53b4ba9b010d32b9da2  kanit-latin-800-italic.woff2
89d4db450fbbc969f67c812452c80168445ff9e5293b6c7d6d32645c496edaa1  kanit-latin-ext-700-italic.woff2
84c2ec68b96030f505b01f6193f46060d15a13ccd39168298915f34505f69cb4  kanit-latin-ext-800-italic.woff2
```

### Página conferida nas fotos (etapa 4)

Quem conferiu não desenhou a página. O que as fotos mostraram e o que mudou:

| Decisão | Motivo |
|---|---|
| Nenhuma letra do texto abaixo de 20 px. Na prateleira também, com duas exceções: o botão (18 px) e a tela com menos de 360 px (18 px) | Os comandos saíam com 16 px no celular, porque o `.9em` do `pre` e o do `code` se multiplicavam, e a prateleira também. Em 320 px, "recomeçou: arquivo mudou" não cabe em uma linha com 20 px |
| O parágrafo de links e os títulos têm pelo menos 24 px. A ficha pede 22 px no título | Os 44 px de toque abriam uma entrelinha de 2,3 vezes no celular, e parecia texto em espaço duplo |
| Saiu a segunda frase da abertura ("Corta o arquivo em pedaços...") | Repetia o título, e em 320 px empurrava o primeiro link para trás da prateleira |
| O sinal de concluído é um caractere preso por espaço que não quebra | Desenhado com borda, ele caía sozinho na linha de baixo em 375 px |
| Os comandos só quebram em espaço ou depois de uma barra do endereço (`<wbr>`) | Em 375 px saía "fetc" em uma linha e "hrush" na outra |
| "concluído após a queda", "concluído, arquivo novo" e "recomeçou: arquivo mudou" | Os textos de antes não cabem em uma linha com a letra maior |
| Saiu o `npm run record`: as fotos da página no repositório vêm do artefato `page-photos` do CI | Teste de navegador não roda no Mac, e a mesma foto saía de dois lugares |
| Na foto da página inteira a janela cresce até a altura da página | Antes a prateleira, que é presa na tela, saía no meio do texto |
| Imagens da janela e das quatro telas refeitas com `cargo xtask capture` | As de antes mostravam a pasta temporária com o nome antigo do projeto. O vídeo já tinha o nome novo e ficou |

### README, validação e conferência final (etapa 5)

O que mudou entre o plano e a execução:

| Plano | O que aconteceu |
|---|---|
| Até três execuções do `ci` para o Ctrl-C no Windows, com `windows-sys` de reserva | Passou na primeira. `windows-sys` não entrou |
| Página fechada com o `page` verde na ponta | Fechou em 26/12/2026, em `e842660`, depois de mais um conserto em 320 px |
| Imagens novas da página em `docs/evidence/design/` | Entraram as nove da execução 51907940311 |
| Dois commits com `Co-Authored-By` deixados no histórico | Já não estavam lá: o histórico foi reescrito em 24/12/2026, antes do primeiro envio. Nada a fazer |
| Links da página conforme a ficha | Entrou um quinto, o do servidor que entrega menos (etapa 3) |

| Decisão | Motivo |
|---|---|
| Em 320 px a margem interna dos comandos é de 16 px, e não 20 | Cabem as 20 letras de `cargo run --release` com o espaço do fim, que o Chromium e o WebKit contam na largura. A letra de 20 px e o teste não mudaram |
| Nenhum navegador foi aberto no Mac | Está proibido neste computador. A prova é a do `page` |
| As nove fotos da página antiga saíram do repositório antes de haver novas | Mostravam o nome antigo e o desenho recusado. Prova errada é pior que prova que falta |
| O botão da prateleira tem 11,5rem abaixo de 1000 px, e um teste exige 8 px livres de cada lado do texto | Com 10,5rem o texto encostava na borda. Conferido no `page`, nos três navegadores |
| Na foto da página inteira o vídeo sai sem os controles | O Chromium desenha neles o círculo de carregando, que não faz parte da página. Na página eles continuam |
| O critério 30 passa com o macOS provado só localmente | No CI ele só entra em execução manual, com a opção ligada, e ela não foi disparada |
| A pasta padrão de `add` e de `download` continua diferente, e o README diz | É regra do produto: `download` age como `curl`, na pasta em que a pessoa está; `add` entrega à fila, que não tem pasta atual |
| O `CONTRIBUTING.md` deixou de pedir os três navegadores antes do PR | O `page` já roda no PR e guarda as fotos. O comando local continua lá, como opção |

## Janela no desenho da ficha (26/12/2026)

A janela não seguia a ficha de desenho do projeto, que a página já segue. O que era diferente:

| Ficha | Janela de antes |
|---|---|
| Abas de categoria no topo, com a contagem; estado filtra dentro da aba | Lateral com estados, categorias e filas |
| Faixas de 56 px sem cabeçalho, com a barra na metade da largura | Tabela de 7 colunas, linha de 28 px, barra de 12 px |
| Detalhe dentro da faixa, trecho por trecho | Painel embaixo da lista |
| Coluna "Fila e agenda" com régua de 24 horas | Não existia |
| Kanit 700 e 800 itálico | Big Shoulders e IBM Plex Mono, com título de diálogo em caixa alta |
| Claro com fundo laranja; seis cores | Claro branco e cinza, com verde e vermelho |
| Canto reto, corte de 2 px em 200 ms, ritmo constante | Canto de 4 px, corte de 450 ms com lâmina |

O que ficou decidido:

| Decisão | Motivo |
|---|---|
| O que falta da barra é só contorno | No tema claro era quase preto e chamava mais que o que já tinha chegado |
| Concluído é uma linha de 6 px, e não uma barra cheia | Olhando a primeira imagem, os concluídos chamavam mais que os que andavam |
| Erro e aviso sem cor própria: ícone, texto forte e hachura | A ficha tem seis cores, e vermelho sobre laranja não passa no contraste |
| O texto continua em IBM Plex Sans | O egui precisa de uma fonte embutida, e com a do sistema a imagem conferida mudaria de um computador para outro |
| Kanit convertida dos WOFF2 que já estavam em `site/fonts/` | Nada foi baixado. Somas em `assets/README.md` |
| Na janela o algarismo da Kanit fica na largura dele, ao contrário da página | Em casa de largura fixa, `0:11` saía `0:1 1` e parecia erro de digitação. O número é alinhado à direita e muda uma vez por segundo |
| O menu "Ordem" mantém as sete ordens da tabela | A ficha tira o cabeçalho, e o critério 20 pede ordenar por qualquer coluna |
| Trocar de aba solta o estado e a fila | Aba nova que abre vazia por causa de um filtro esquecido parece defeito |
| Abaixo de 640 px de lista a barra ocupa um terço | Com metade, sobravam sete letras do nome |
| `remove` ganhou `DELETE /v1/downloads/<id>` na API | A causa era essa: quem segura a trava é a janela, e a API dela não tinha como remover. Vale no lugar da decisão da revisão do plano |
| Motivo da rede traduzido na hora de mostrar, em `readable_reason` | O estado guarda o texto técnico, que é o que ajuda a achar o defeito. Texto que a tabela não conhece vira "falha na conexão", nunca inglês na tela |
| A API também traduz, num ponto só: a saída de todo pedido recusado (`Context::respond`) | A extensão mostra o texto como veio, e o certificado recusado chegava como "invalid peer certificate: UnknownIssuer" |
| Motivo de disco entrou na tabela, e corpo que a API não lê ou porta que não abre têm frase própria | Eram os outros caminhos da API com texto do sistema ou da biblioteca. Quem escreve um cliente perde o detalhe do JSON inválido: os campos estão em `architecture.md` |
| "A pasta não está acessível" não cita mais o erro do sistema | A frase já diz o que fazer, e o erro vinha em inglês no meio dela |
| A régua pede um quadro na virada do minuto, em segundo inteiro | Sem isso o horário congelava com a janela parada. O atraso é de menos de 1 s, e a janela parada desenha uma vez por minuto |
| Trecho com menos de 4 px vira um traço de 2 px na barra | Os dois cortes cobriam o trecho inteiro, e o recém-dividido sumia. Nessa largura não dá para ver quanto dele chegou: o detalhe mostra |
| A página mostra a lista de exemplo, e não mais a foto da janela real | No GitHub a janela real sai em 1024 px, sem densidade dobrada. Ela fica em `docs/evidence/design/window-*.png`, como prova |
| Imagens e vídeo refeitos no GitHub, pela opção `images` do `ci` | Neste Mac, tela e gravação não rodam |
| O tema de fábrica continua escuro | A ficha diz claro. Mudar troca a cara do programa para quem já usa: é decisão do dono |

## Testes de tempo no Windows (26/12/2026)

Sete testes caíam de vez em quando no `windows-latest`. Seis apostavam no relógio, e o sétimo caía por um defeito da janela. Um segundo defeito, no disco do Windows, atrasava o começo de todo download grande. Os números estão em `docs/validation.md`.

| Decisão | Motivo |
|---|---|
| No Windows, o `.fetchrush` de 16 MiB ou mais é marcado como esparso pelo `fsutil`, antes de ganhar tamanho | Defeito real: `docs/architecture.md` prometia arquivo esparso, e o NTFS não faz isso sozinho. O primeiro bloco do último trecho fazia o sistema escrever zeros em tudo que vem antes, com o andamento parado: 5,2 s mais 2,1 s de gravação em 1 GiB, contra 0,1 ms mais 41 ms |
| `fsutil`, e não `FSCTL_SET_SPARSE` direto | A chamada direta pede `unsafe`, que o projeto proíbe, e não achei no crates.io uma biblioteca só para isso. O `fsutil` custa uns 20 ms por download (o pior de 4.800, com o computador ocupado, levou 0,42 s) e funciona sem administrador. Se ele falhar, sobra a espera de antes |
| O servidor de falhas ganhou `holds_from`: fica mudo a partir de uma posição do arquivo | A pausa no meio dependia de o disco andar antes de a rede trazer o resto. Agora o fim só sai depois da pausa. Vale para todos os testes que usam `download_until`, não só para os dois que caíram |
| O critério 11 conta segundos do servidor (`allowance`), e não do computador | Cada segundo dá mais 1 MiB a cada conexão, e o seguinte só começa com tudo no disco. Prova a divisão em oito conexões simultâneas sem medir o disco do GitHub. O tempo de relógio do processo inteiro continua no `cargo xtask measure` |
| Os dois testes do critério 13 não gravam o diário durante a medida | O andamento só conta o que foi escrito, e cada gravação para o escritor. Com o diário a cada 50 ms, o teste media o disco. A 0,5 MiB/s a média passou de 12 para 24 s: o andamento sobe em blocos de até 408 KiB, só cabiam 15, e três a menos derrubavam o teste (2 vezes em 300). Os 12 primeiros segundos continuam barrando a taxa velha. A tolerância, os 10 s e os 2 s não mudaram |
| No Ctrl-C com o arquivo recém-terminado, a saída do processo é um cano entupido | Quem termina antes do sinal fica preso ao mostrar o caminho. O sinal sempre acha o processo vivo, com o arquivo pronto |
| A janela recebe a porta nova e a resposta de "Salvar" no mesmo quadro | Defeito real, em todos os sistemas: a barra anunciava a porta com o formulário ainda aberto. Quem clicasse em "Ajustes" nesse instante perdia o clique. O conserto está na ordem do `bridge.rs`, e o teste de Ajustes não ganhou espera nenhuma |
| `criterion_14_refusal_before_the_first_206` não tem mais limite de 10 s: o `Retry-After` virou uma hora | Oitavo teste, achado na matriz. Cada trecho que acaba espera o `sync_data`, e na rodada mais lenta medida isso foi 8,28 dos 8,78 s. O motor nunca obedeceu ao `Retry-After`: foram 5 recusas nas 300 rodadas. Agora quem obedecer não termina no prazo do teste, com qualquer disco |
| A porta livre do teste de Ajustes é a 4750 | Achada na matriz, depois do primeiro conserto: uma porta da faixa comum, solta por um instante, foi para o servidor de outro teste |
