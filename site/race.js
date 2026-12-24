// Reproduz data/trace.json: onde cada trecho de um download real estava a cada 250 ms.
// Sem isto (ou sem JavaScript) a página mostra um quadro fixo da mesma medida.
(() => {
    const race = document.querySelector('[data-race]');
    const [eight, one] = [Number(race.dataset.eight), Number(race.dataset.one)];
    const STILL_FRAME = 2.035;
    // O arquivo começa inteiro e se corta neste tempo, em segundos.
    const SPLIT = 0.25;
    const part = (name) => race.querySelector(`[data-${name}]`);
    const mapEight = part('map-eight');
    const mapOne = part('map-one');
    const button = part('button');
    const time = part('time');
    const notice = part('notice');
    const reducedMotion = matchMedia('(prefers-reduced-motion: reduce)').matches;
    let trace;
    let now = 0;
    let animation = 0;

    const format = (value) => value.toLocaleString('pt-BR', { minimumFractionDigits: 2, maximumFractionDigits: 2 });

    /** Os trechos no instante `ms`, entre os dois quadros medidos em volta dele. */
    function segmentsAt(ms) {
        const next = trace.frames.findIndex((frame) => frame.ms > ms);
        if (next === -1) return trace.frames.at(-1).segments;
        const after = trace.frames[next];
        const before = trace.frames[next - 1] ?? { ms: 0, segments: [] };
        const fraction = (ms - before.ms) / (after.ms - before.ms);
        return after.segments.map((segment) => {
            const from = before.segments.find(({ start }) => start === segment.start)?.position ?? segment.start;
            return { ...segment, position: from + (segment.position - from) * fraction };
        });
    }

    function paint(map, segments) {
        while (map.children.length < segments.length) map.append(map.firstElementChild.cloneNode(true));
        while (map.children.length > segments.length) map.lastElementChild.remove();
        segments.forEach(({ start, position, end }, index) => {
            const filled = (position - start) / (end - start);
            const element = map.children[index];
            element.style.flexGrow = end - start;
            element.style.setProperty('--filled', filled);
            element.classList.toggle('full', filled >= 1);
            element.classList.toggle('empty', filled <= 0);
        });
        const downloaded = segments.reduce((sum, { start, position }) => sum + position - start, 0);
        const fraction = downloaded / trace.total;
        map.dataset.status = fraction >= 1 ? 'completed' : 'downloading';
        map.setAttribute('aria-label', `${Math.floor(fraction * 100)}% baixado em ${segments.length} trecho(s)`);
        map.closest('.lane').querySelector('small').textContent = `${Math.floor(fraction * 100)}%`;
    }

    function show(seconds) {
        now = Math.min(seconds, one);
        if (now < SPLIT) mapEight.style.setProperty('--gap', `${3 * now / SPLIT}px`);
        else mapEight.style.removeProperty('--gap');
        paint(mapEight, now >= eight ? trace.frames.at(-1).segments : segmentsAt(now * 1000));
        paint(mapOne, [{ start: 0, position: trace.total * (now / one), end: trace.total }]);
        part('clock').textContent = `${format(now)} s`;
        time.value = now;
        time.setAttribute('aria-valuetext', `${format(now)} segundos`);
        let text = 'Baixando: os 8 trechos enchem ao mesmo tempo.';
        if (now >= eight) text = 'Com 8 conexões o arquivo está pronto. Com 1, ainda baixando.';
        if (now >= one) text = 'Os dois terminaram, com o mesmo arquivo.';
        // Só escreve quando muda, para o leitor de tela não repetir a cada quadro.
        if (notice.textContent !== text) notice.textContent = text;
    }

    function stop() {
        cancelAnimationFrame(animation);
        animation = 0;
        button.textContent = now >= one ? 'Repetir' : 'Tocar';
    }

    function play() {
        if (now >= one) now = 0;
        const began = performance.now() - now * 1000;
        button.textContent = 'Pausar';
        const step = (instant) => {
            show(Math.max(0, instant - began) / 1000);
            if (now >= one) return stop();
            animation = requestAnimationFrame(step);
        };
        animation = requestAnimationFrame(step);
    }

    async function start() {
        notice.textContent = 'Carregando a medida…';
        try {
            const response = await fetch('data/trace.json');
            if (!response.ok) throw new Error(`trace: ${response.status}`);
            trace = await response.json();
            if (!trace.frames?.length) throw new Error('empty trace');
        } catch {
            notice.textContent = 'Não deu para carregar a animação. As barras mostram a medida aos 2,0 s.';
            notice.dataset.failed = '';
            return;
        }
        time.max = one;
        part('controls').hidden = false;
        time.addEventListener('input', () => {
            stop();
            show(Number(time.value));
            stop();
        });
        if (reducedMotion) {
            button.hidden = true;
            part('controls').classList.add('without-button');
            show(STILL_FRAME);
            return;
        }
        button.addEventListener('click', () => (animation ? stop() : play()));
        show(0);
        play();
    }

    start();
})();
