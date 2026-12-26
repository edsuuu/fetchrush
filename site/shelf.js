// A prateleira de downloads: cada link com `data-case` mostra um caso nela, no tempo medido em data/.
// Sem isto (ou sem JavaScript) os links abrem os dados da medida e a prateleira mostra o resultado, parado.
const FALLEN = 1400;
const RESUMING = 1000;
const CONNECTING = 200;

/** Quanto do trecho `index` já tinha chegado no instante `ms`, entre os dois quadros medidos em volta dele. */
function fillAt({ frames }, index, ms) {
    const fillIn = ({ segments }) => {
        const { start, position, end } = segments[index];
        return (position - start) / (end - start);
    };
    const next = frames.findIndex((frame) => frame.ms > ms);
    if (next === -1) return fillIn(frames.at(-1));
    const [began, from] = next === 0 ? [0, 0] : [frames[next - 1].ms, fillIn(frames[next - 1])];
    return from + (fillIn(frames[next]) - from) * (ms - began) / (frames[next].ms - began);
}

/** O trecho que cai quando a rede é derrubada: o quinto, ou o único. */
export const droppedIn = (trace) => Math.min(5, trace.frames[0].segments.length) - 1;

/**
 * O download no instante `ms`: o estado, o relógio e o preenchimento (0 a 1) de cada trecho.
 * O trecho que cai fica parado enquanto a rede não volta; os outros seguem.
 */
export function frameAt(trace, ms, { drops = [], changedAt, failsAt } = {}) {
    const changed = ms >= changedAt;
    const clock = changed ? ms - changedAt : Math.min(ms, failsAt ?? Infinity);
    const outage = drops.reduce((sum, at) => sum + Math.min(Math.max(clock - at, 0), FALLEN + RESUMING), 0);
    const fills = trace.frames[0].segments.map((_, index) =>
        fillAt(trace, index, index === droppedIn(trace) ? clock - outage : clock));
    const sinceDrop = clock - (drops.at(-1) ?? -Infinity);

    let status = 'downloading';
    if (changed) status = 'restarted';
    if (ms < CONNECTING) status = 'connecting';
    if (sinceDrop < FALLEN + RESUMING) status = sinceDrop < FALLEN ? 'fallen' : 'resuming';
    if (!changed && ms >= failsAt) status = 'error';
    if (fills.every((fill) => fill === 1)) status = 'completed';
    return { status, clock, fills };
}

const decimal = (value) => value.toLocaleString('pt-BR', { minimumFractionDigits: 2, maximumFractionDigits: 2 });

class Download {
    constructor(element, name, { trace, seconds, finished, ...plan }) {
        Object.assign(this, { element, names: [name], trace, seconds, finished, plan });
        this.segments = trace.frames[0].segments.map(() => {
            const segment = document.createElement('i');
            segment.className = 'segment';
            return segment;
        });
        delete element.dataset.status;
        this.part('bar').replaceChildren(...this.segments);
    }

    part(name) {
        return this.element.querySelector(`[data-${name}]`);
    }

    get running() {
        return this.element.isConnected && !['completed', 'error'].includes(this.frame.status);
    }

    play() {
        const began = performance.now();
        const reduced = matchMedia('(prefers-reduced-motion: reduce)').matches;
        const step = (instant) => {
            this.show(reduced ? Infinity : Math.max(0, instant - began));
            if (this.running) requestAnimationFrame(step);
        };
        step(began);
    }

    /** Derruba a rede ou troca o arquivo com o download andando. Daí em diante não há tempo medido. */
    interrupt(name, { finished }) {
        if (['fallen', 'resuming'].includes(this.frame.status) && name === 'drop') return;
        this.plan = name === 'drop'
            ? { ...this.plan, drops: [...this.plan.drops ?? [], this.frame.clock] }
            : { changedAt: this.ms };
        this.names.push(name);
        this.seconds = undefined;
        this.finished = finished;
    }

    show(ms) {
        this.ms = ms;
        this.frame = frameAt(this.trace, ms, this.plan);
        const { status, clock, fills } = this.frame;
        const dropped = droppedIn(this.trace);
        const count = fills.length;
        this.segments.forEach((segment, index) => {
            segment.style.setProperty('--filled', fills[index]);
            segment.dataset.status = index === dropped ? status : '';
        });
        const percent = Math.floor(100 * fills.reduce((sum, fill) => sum + fill, 0) / count);
        this.paintClock(this.seconds ? `${decimal(Math.min(clock / 1000, this.seconds))} s` : `${percent}%`);
        if (this.element.dataset.status === status) return;

        this.element.dataset.status = status;
        this.part('state').textContent = {
            connecting: 'conectando',
            downloading: `baixando em ${count} ${count === 1 ? 'trecho' : 'trechos'}`,
            fallen: `trecho ${dropped + 1} caiu`,
            resuming: `trecho ${dropped + 1} retomando`,
            restarted: 'recomeçou: o arquivo mudou',
            completed: this.finished,
            error: 'com erro: o arquivo veio menor',
        }[status];
        this.markLinks(status);
        if (this.element.matches(':last-child')) {
            const offline = ['fallen', 'resuming'].includes(status);
            document.querySelector('button[data-case="drop"]').setAttribute('aria-disabled', offline);
        }
        if (!this.running) this.paintClock(this.seconds ? `${decimal(this.seconds)} s` : `${percent}%`);
    }

    /** A Kanit não tem algarismos tabulares: com o relógio andando, cada um ocupa uma casa de largura fixa. */
    paintClock(text) {
        const clock = this.part('clock');
        clock.setAttribute('aria-hidden', this.running);
        if (!this.running) {
            clock.textContent = text;
            return;
        }
        clock.replaceChildren(...[...text].map((character) => {
            if (!/\d/.test(character)) return character;
            const digit = document.createElement('i');
            digit.textContent = character;
            return digit;
        }));
    }

    markLinks(status) {
        for (const name of this.names) {
            for (const link of document.querySelectorAll(`a[data-case="${name}"]`)) link.dataset.status = status;
        }
    }

    close() {
        if (this.running) this.markLinks('');
        this.element.remove();
    }
}

async function start() {
    const [trace, measured] = await Promise.all(['trace', 'measurements'].map(async (name) => {
        const response = await fetch(`data/${name}.json`);
        if (!response.ok) throw new Error(`${name}: ${response.status}`);
        return response.json();
    }));
    // Com uma conexão só o total foi medido: ela avança por igual até ele.
    const single = {
        frames: [{ ms: measured.seconds_1_connection * 1000, segments: [{ start: 0, position: 1, end: 1 }] }],
    };
    const cases = {
        eight: { trace, seconds: measured.seconds_8_connections, finished: 'concluído com 8 conexões' },
        one: { trace: single, seconds: measured.seconds_1_connection, finished: 'concluído com 1 conexão' },
        drop: { trace, drops: [1500], finished: 'concluído, trecho retomado' },
        change: { trace, changedAt: 2000, finished: 'concluído com o arquivo novo' },
        short: { trace, failsAt: 3000 },
    };
    const items = document.querySelector('[data-items]');
    const measuredResult = items.firstElementChild;
    const template = measuredResult.cloneNode(true);
    let downloads = [];

    function run(name) {
        const current = downloads.at(-1);
        if (['drop', 'change'].includes(name) && current?.running) {
            current.interrupt(name, cases[name]);
            return;
        }
        // Cabem dois na prateleira, e o mesmo caso não aparece duas vezes.
        for (const download of downloads) {
            if (download.names.includes(name) || download !== current) download.close();
        }
        downloads = downloads.filter(({ element }) => element.isConnected);
        if (name === 'eight' || downloads.length === 1) measuredResult.remove();
        const download = new Download(template.cloneNode(true), name, cases[name]);
        downloads.push(download);
        items.append(download.element);
        download.play();
    }

    for (const trigger of document.querySelectorAll('[data-case]')) {
        trigger.hidden = false;
        trigger.addEventListener('click', (event) => {
            event.preventDefault();
            run(trigger.dataset.case);
        });
    }
    document.documentElement.dataset.shelf = 'ready';
}

if (globalThis.document) start().catch((error) => console.warn('A prateleira fica com o resultado medido.', error));
