# Puxa: decisões

Tomadas sem aprovação humana, em 23/12/2026, no planejamento. As decisões técnicas com alternativa e motivo estão em `docs/arquitetura.md`; aqui ficam os cortes de escopo e o que muda o que o estudo do IDM lista.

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
| Protótipos do planejamento não entram no repositório | Os resultados estão em `docs/arquitetura.md`; o código era descartável |
