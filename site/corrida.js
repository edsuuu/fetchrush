// Reproduz dados/traco.json: onde cada trecho de um download real estava a cada 250 ms.
// Sem isto (ou sem JavaScript) a página mostra um quadro fixo da mesma medida.
(() => {
    const corrida = document.querySelector('[data-corrida]');
    const [oito, uma] = [Number(corrida.dataset.oito), Number(corrida.dataset.uma)];
    const QUADRO_FIXO = 2.035;
    const parte = (nome) => corrida.querySelector(`[data-${nome}]`);
    const mapaOito = parte('mapa-oito');
    const mapaUma = parte('mapa-uma');
    const botao = parte('botao');
    const tempo = parte('tempo');
    // Não é `data-estado`: esse atributo também é dos mapas.
    const aviso = parte('aviso');
    const semMovimento = matchMedia('(prefers-reduced-motion: reduce)').matches;
    let traco;
    let agora = 0;
    let quadro = 0;

    const numero = (valor, casas) => valor.toLocaleString('pt-BR', {
        minimumFractionDigits: casas, maximumFractionDigits: casas,
    });

    /** Os trechos no instante `ms`, entre os dois quadros medidos em volta dele. */
    function trechosEm(ms) {
        const proximo = traco.quadros.findIndex((q) => q.ms > ms);
        if (proximo === -1) return traco.quadros.at(-1).trechos;
        const depois = traco.quadros[proximo];
        const antes = traco.quadros[proximo - 1] ?? { ms: 0, trechos: [] };
        const fracao = (ms - antes.ms) / (depois.ms - antes.ms);
        return depois.trechos.map((trecho) => {
            const de = antes.trechos.find(({ inicio }) => inicio === trecho.inicio)?.posicao ?? trecho.inicio;
            return { ...trecho, posicao: de + (trecho.posicao - de) * fracao };
        });
    }

    function pintar(mapa, trechos) {
        while (mapa.children.length < trechos.length) mapa.append(mapa.firstElementChild.cloneNode(true));
        while (mapa.children.length > trechos.length) mapa.lastElementChild.remove();
        trechos.forEach(({ inicio, posicao, fim }, indice) => {
            const cheio = (posicao - inicio) / (fim - inicio);
            const elemento = mapa.children[indice];
            elemento.style.flexGrow = fim - inicio;
            elemento.style.setProperty('--f', cheio);
            elemento.classList.toggle('pronto', cheio >= 1);
            elemento.classList.toggle('vazio', cheio <= 0);
        });
        const baixados = trechos.reduce((soma, { inicio, posicao }) => soma + posicao - inicio, 0);
        const fracao = baixados / traco.total;
        mapa.dataset.estado = fracao >= 1 ? 'concluido' : 'baixando';
        mapa.setAttribute('aria-label', `${Math.floor(fracao * 100)}% baixado em ${trechos.length} trecho(s)`);
        mapa.closest('.pista').querySelector('small').textContent = `${Math.floor(fracao * 100)}%`;
    }

    function mostrar(segundos) {
        agora = Math.min(segundos, uma);
        pintar(mapaOito, agora >= oito ? traco.quadros.at(-1).trechos : trechosEm(agora * 1000));
        pintar(mapaUma, [{ inicio: 0, posicao: traco.total * (agora / uma), fim: traco.total }]);
        parte('relogio').textContent = `${numero(agora, 2)} s`;
        tempo.value = agora;
        tempo.setAttribute('aria-valuetext', `${numero(agora, 2)} segundos`);
        let texto = 'Baixando: os 8 trechos enchem ao mesmo tempo.';
        if (agora >= oito) texto = 'Com 8 conexões o arquivo está pronto. Com 1, ainda baixando.';
        if (agora >= uma) texto = 'Os dois terminaram, com o mesmo arquivo.';
        // Só escreve quando muda, para o leitor de tela não repetir a cada quadro.
        if (aviso.textContent !== texto) aviso.textContent = texto;
    }

    function parar() {
        cancelAnimationFrame(quadro);
        quadro = 0;
        botao.textContent = agora >= uma ? 'Repetir' : 'Tocar';
    }

    function tocar() {
        if (agora >= uma) agora = 0;
        const comeco = performance.now() - agora * 1000;
        botao.textContent = 'Pausar';
        const passo = (instante) => {
            mostrar(Math.max(0, instante - comeco) / 1000);
            if (agora >= uma) return parar();
            quadro = requestAnimationFrame(passo);
        };
        quadro = requestAnimationFrame(passo);
    }

    async function iniciar() {
        aviso.textContent = 'Carregando a medida…';
        try {
            const resposta = await fetch('dados/traco.json');
            if (!resposta.ok) throw new Error(`traço: ${resposta.status}`);
            traco = await resposta.json();
            if (!traco.quadros?.length) throw new Error('traço vazio');
        } catch {
            aviso.textContent = 'Não deu para carregar a animação. As barras mostram a medida aos 2,0 s.';
            aviso.dataset.falha = '';
            return;
        }
        tempo.max = uma;
        parte('controles').hidden = false;
        tempo.addEventListener('input', () => {
            parar();
            mostrar(Number(tempo.value));
            parar();
        });
        if (semMovimento) {
            botao.hidden = true;
            parte('controles').classList.add('sem-botao');
            mostrar(QUADRO_FIXO);
            return;
        }
        botao.addEventListener('click', () => (quadro ? parar() : tocar()));
        mostrar(0);
        tocar();
    }

    iniciar();
})();
