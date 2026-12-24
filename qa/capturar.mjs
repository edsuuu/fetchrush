// Confere `site/` no Chromium, no Firefox e no WebKit do Playwright, sem janela, em seis larguras, nos
// dois temas, com e sem movimento reduzido. Uso, da raiz:
//
//   node qa/capturar.mjs                    os três navegadores
//   node qa/capturar.mjs firefox webkit     só estes
//   node qa/capturar.mjs --gravar           também refaz docs/evidencias/design/site-*.png
import assert from 'node:assert/strict';
import { once } from 'node:events';
import { existsSync, mkdirSync, mkdtempSync, readdirSync, readFileSync, rmSync } from 'node:fs';
import { createServer } from 'node:http';
import { tmpdir } from 'node:os';
import { extname, join, sep } from 'node:path';
import { fileURLToPath } from 'node:url';
import * as playwright from 'playwright-core';

const RAIZ = fileURLToPath(new URL('..', import.meta.url));
const SITE = join(RAIZ, 'site');
const IMAGENS = join(RAIZ, 'docs/evidencias/design');
const TELAS = [
    { width: 320, height: 568 }, { width: 375, height: 667 }, { width: 768, height: 1024 },
    { width: 1024, height: 768 }, { width: 1440, height: 900 }, { width: 1920, height: 1080 },
];
const NAVEGADORES = ['chromium', 'firefox', 'webkit'];
const TEMAS = [['escuro', 'dark'], ['claro', 'light']];
const argumentos = process.argv.slice(2);
const pedidos = argumentos.filter((argumento) => argumento !== '--gravar');
assert.ok(pedidos.every((nome) => NAVEGADORES.includes(nome)), `use ${NAVEGADORES.join(', ')} ou --gravar`);
const GRAVAR = new Set(argumentos.includes('--gravar') ? [375, 768, 1440].map((largura) => `chromium ${largura} normal`) : []);
const TIPOS = {
    '.html': 'text/html; charset=utf-8', '.css': 'text/css', '.js': 'text/javascript',
    '.json': 'application/json', '.svg': 'image/svg+xml', '.png': 'image/png',
    '.woff2': 'font/woff2', '.txt': 'text/plain; charset=utf-8', '.mp4': 'video/mp4',
};

const ler = (caminho) => readFileSync(join(RAIZ, caminho), 'utf8');

/** O que a página afirma tem de ser o que foi medido. */
function conferirDados() {
    for (const nome of ['traco.json', 'medicoes.json']) {
        assert.equal(ler(`site/dados/${nome}`), ler(`docs/evidencias/${nome}`), `site/dados/${nome} está velho`);
    }
    const medida = JSON.parse(ler('docs/evidencias/medicoes.json'));
    const pagina = ler('site/index.html');
    const br = (valor) => valor.toFixed(2).replace('.', ',');
    const esperado = [
        `data-oito="${medida.segundos_8_conexoes}"`,
        `data-uma="${medida.segundos_1_conexao}"`,
        `${br(medida.segundos_8_conexoes)} s`,
        `${br(medida.segundos_1_conexao)} s`,
        `${br(medida.vezes_mais_rapido)} vezes`,
        `arquivo de ${medida.arquivo_mib} MiB`,
        `Medida de ${medida.data.split('-').reverse().join('/')}`,
    ];
    for (const trecho of esperado) assert.ok(pagina.includes(trecho), `a página não diz "${trecho}"`);
}

/** Serve `site/` na primeira porta livre da faixa do projeto, sem a 4260, que é da API. */
async function servir() {
    const servidor = createServer((pedido, resposta) => {
        const caminho = decodeURIComponent(new URL(pedido.url, 'http://x').pathname);
        const arquivo = join(SITE, caminho.endsWith('/') ? `${caminho}index.html` : caminho);
        if (!arquivo.startsWith(SITE + sep) || !existsSync(arquivo)) return resposta.writeHead(404).end();
        const conteudo = readFileSync(arquivo);
        const tipo = { 'Content-Type': TIPOS[extname(arquivo)] ?? 'application/octet-stream' };
        // Como o GitHub Pages: sem intervalo, o WebKit não toca o vídeo.
        const intervalo = /^bytes=(\d+)-(\d*)$/.exec(pedido.headers.range ?? '');
        if (!intervalo) return resposta.writeHead(200, tipo).end(conteudo);
        const inicio = Number(intervalo[1]);
        const fim = Math.min(Number(intervalo[2] || Infinity), conteudo.length - 1);
        resposta.writeHead(206, { ...tipo, 'Content-Range': `bytes ${inicio}-${fim}/${conteudo.length}` });
        resposta.end(conteudo.subarray(inicio, fim + 1));
    });
    for (let porta = 4269; porta > 4260; porta -= 1) {
        servidor.listen(porta, '127.0.0.1');
        try {
            await once(servidor, 'listening');
            return { servidor, url: `http://127.0.0.1:${porta}/` };
        } catch (erro) {
            if (erro.code !== 'EADDRINUSE') throw erro;
        }
    }
    throw new Error('nenhuma porta livre entre 4261 e 4269');
}

async function abrir(navegador, url, opcoes) {
    const contexto = await navegador.newContext(opcoes);
    const pagina = await contexto.newPage();
    const problemas = [];
    pagina.on('console', (mensagem) => mensagem.type() === 'error' && problemas.push(mensagem.text()));
    pagina.on('pageerror', (erro) => problemas.push(erro.message));
    pagina.on('response', (resposta) => resposta.status() >= 400 && problemas.push(`${resposta.status()} ${resposta.url()}`));
    await pagina.goto(url);
    return { contexto, pagina, problemas };
}

/** Elementos que passam da largura da tela: rolagem horizontal ou texto cortado. */
const sobras = () => {
    const largura = document.documentElement.clientWidth;
    const fora = [...document.querySelectorAll('body *')]
        .filter((elemento) => {
            const caixa = elemento.getBoundingClientRect();
            return caixa.width > 0 && (caixa.right > largura + 0.5 || elemento.scrollWidth > elemento.clientWidth + 1
                && getComputedStyle(elemento).overflowX !== 'visible');
        })
        .map((elemento) => `${elemento.tagName.toLowerCase()}.${elemento.className}`);
    if (document.documentElement.scrollWidth > largura) fora.unshift('a página rola para o lado');
    return fora;
};

/** Texto abaixo do contraste AA contra o fundo que está atrás dele. */
const contrasteBaixo = () => {
    const luz = (cor) => cor.match(/[\d.]+/g).slice(0, 3)
        .map((canal) => canal / 255)
        .map((canal) => (canal <= 0.04045 ? canal / 12.92 : ((canal + 0.055) / 1.055) ** 2.4))
        .reduce((soma, canal, indice) => soma + canal * [0.2126, 0.7152, 0.0722][indice], 0);
    const fundoDe = (elemento) => {
        for (let atual = elemento; atual; atual = atual.parentElement) {
            const cor = getComputedStyle(atual).backgroundColor;
            if (cor !== 'rgba(0, 0, 0, 0)') return cor;
        }
    };
    return [...document.querySelectorAll('body *')]
        .filter((elemento) => elemento.checkVisibility() && [...elemento.childNodes]
            .some((no) => no.nodeType === Node.TEXT_NODE && no.textContent.trim()))
        .flatMap((elemento) => {
            const { color, fontSize, fontWeight } = getComputedStyle(elemento);
            const [claro, escuro] = [luz(color), luz(fundoDe(elemento))].sort((a, b) => b - a);
            const razao = (claro + 0.05) / (escuro + 0.05);
            const grande = parseFloat(fontSize) >= 24 || (parseFloat(fontSize) >= 18.66 && fontWeight >= 700);
            return razao < (grande ? 3 : 4.5) ? [`${elemento.textContent.trim().slice(0, 40)}: ${razao.toFixed(2)}`] : [];
        });
};

/** Mídias de `site/midia/` que a página carregou em alguma tela ou tema. */
const carregadas = new Set();

/** Toda imagem decodificada e o vídeo tocando: devolve o nome do que foi carregado. */
const midias = async () => {
    const video = document.querySelector('video');
    const espera = (ms) => new Promise((pronto) => setTimeout(pronto, ms));
    const andar = async () => {
        await video.play();
        while (video.currentTime === 0) await espera(50);
    };
    const parado = espera(15_000).then(() => { throw new Error('o vídeo não tocou em 15 s'); });
    await Promise.race([andar(), parado]);
    const tocado = video.currentSrc;
    // Volta à capa, que é o que se vê antes de tocar.
    video.load();
    return [video.poster, tocado, ...[...document.images].map((imagem) => imagem.currentSrc)]
        .filter((endereco) => endereco.includes('/midia/'))
        .map((endereco) => endereco.split('/midia/')[1]);
};

/** Alvo de toque menor que 24 px. O link no meio de um parágrafo fica de fora, como na WCAG 2.5.8. */
const alvosPequenos = () => [...document.querySelectorAll('a[href], button, input, summary, video')]
    .filter((elemento) => elemento.checkVisibility() && !elemento.closest('p'))
    .flatMap((elemento) => {
        const { width, height } = elemento.getBoundingClientRect();
        const nome = elemento.textContent.trim().slice(0, 40) || elemento.tagName;
        return Math.min(width, height) < 24 ? [`${nome}: ${width.toFixed(1)} x ${height.toFixed(1)}`] : [];
    });

/** Controle ou número que quebrou em duas linhas, e texto escrito por cima de outro. */
const textoTorto = () => {
    const linhasDe = (no) => {
        const trecho = document.createRange();
        trecho.selectNodeContents(no);
        return [...trecho.getClientRects()].filter(({ width, height }) => width > 1 && height > 1);
    };
    const quebrados = [...document.querySelectorAll('.relogio, .botao, .topo nav a, .rodape a')]
        .filter((elemento) => elemento.checkVisibility())
        .filter((elemento) => new Set(linhasDe(elemento).map(({ top }) => Math.round(top))).size > 1)
        .map((elemento) => `quebrou em duas linhas: ${elemento.textContent.trim()}`);

    const textos = [];
    const andar = document.createTreeWalker(document.body, NodeFilter.SHOW_TEXT);
    while (andar.nextNode()) {
        const no = andar.currentNode;
        if (no.data.trim() && no.parentElement.checkVisibility()) {
            textos.push(...linhasDe(no).map((caixa) => ({ no, caixa })));
        }
    }
    const sobrepostos = textos.flatMap(({ no, caixa }, indice) => textos.slice(indice + 1)
        .filter(({ no: outro, caixa: dele }) => {
            const largura = Math.min(caixa.right, dele.right) - Math.max(caixa.left, dele.left);
            const altura = Math.min(caixa.bottom, dele.bottom) - Math.max(caixa.top, dele.top);
            // A caixa de uma linha é mais alta que a letra: encostar um pouco não é sobrepor.
            return outro !== no && largura > 1 && altura > 0.4 * Math.min(caixa.height, dele.height);
        })
        .map(({ no: outro }) => `um por cima do outro: ${no.data.trim().slice(0, 30)} e ${outro.data.trim().slice(0, 30)}`));
    return [...quebrados, ...sobrepostos];
};

async function conferirTela(navegador, url, tela, [tema, esquema], movimento) {
    const nome = `${navegador.browserType().name()} ${tela.width} px ${tema}, movimento ${movimento}`;
    const opcoes = { viewport: tela, colorScheme: esquema, reducedMotion: movimento === 'reduzido' ? 'reduce' : 'no-preference' };
    const { contexto, pagina, problemas } = await abrir(navegador, url, opcoes);
    const controle = pagina.locator('[data-tempo]');
    await controle.waitFor();
    if (movimento === 'reduzido') {
        await pagina.waitForTimeout(400);
        assert.equal(await pagina.locator('[data-relogio]').innerText(), '2,04 s', `${nome}: andou sem ninguém pedir`);
        assert.equal(await pagina.locator('[data-botao]').isVisible(), false, nome);
    } else {
        // Sozinha, a medida começa a andar, e o botão para.
        await pagina.waitForFunction(() => Number(document.querySelector('[data-tempo]').value) > 0.3);
        await pagina.getByRole('button', { name: 'Pausar' }).click();
        const parado = await controle.inputValue();
        await pagina.waitForTimeout(300);
        assert.equal(await controle.inputValue(), parado, `${nome}: o Pausar não parou`);
    }
    await controle.fill('2.05');
    await pagina.evaluate(async () => {
        await document.fonts.ready;
        await Promise.all([...document.images].map((imagem) => ((imagem.loading = 'eager'), imagem.decode())));
    });
    assert.ok(await pagina.evaluate(() => [...document.fonts].some((fonte) => fonte.status === 'loaded')), nome);
    for (const midia of await pagina.evaluate(midias)) carregadas.add(midia);
    for (const link of await pagina.locator('.topo nav a').all()) assert.ok(await link.isVisible(), `${nome}: menu`);
    assert.deepEqual(await pagina.evaluate(sobras), [], `${nome}: passa da largura`);
    assert.deepEqual(await pagina.evaluate(contrasteBaixo), [], `${nome}: contraste abaixo de AA`);
    assert.deepEqual(await pagina.evaluate(alvosPequenos), [], `${nome}: alvo de toque menor que 24 px`);
    assert.deepEqual(await pagina.evaluate(textoTorto), [], `${nome}: texto`);
    if (GRAVAR.has(`${navegador.browserType().name()} ${tela.width} ${movimento}`)) {
        // Mexer nos controles rola a tela: a primeira dobra é fotografada do topo.
        await pagina.evaluate(() => scrollTo({ top: 0, behavior: 'instant' }));
        if (tema === 'escuro') await pagina.screenshot({ path: join(IMAGENS, `site-dobra-${tela.width}.png`) });
        await pagina.screenshot({ path: join(IMAGENS, `site-${tema}-${tela.width}.png`), fullPage: true });
    }
    // A medida inteira: os dois terminam.
    await controle.fill(await controle.getAttribute('max'));
    assert.match(await pagina.locator('[data-aviso]').innerText(), /Os dois terminaram/);
    assert.equal(await pagina.locator('.mapa[data-mapa-uma][data-estado=concluido]').count(), 1);
    assert.deepEqual(await pagina.evaluate(textoTorto), [], `${nome}: texto no fim da medida`);
    assert.deepEqual(problemas, [], `${nome}: erros na página`);
    await contexto.close();
}

/** Tudo por Tab, na ordem, com o foco à vista; e todo link local leva a algum lugar. */
async function conferirTecladoELinks(navegador, url) {
    const { contexto, pagina } = await abrir(navegador, url, { viewport: { width: 1440, height: 900 }, reducedMotion: 'reduce' });
    await pagina.locator('[data-tempo]').waitFor();
    const total = await pagina.locator('a[href]:visible, button:visible, input:visible, video:visible').count();
    let anterior = '';
    for (let passo = 0; passo < total; passo += 1) {
        await pagina.keyboard.press('Tab');
        const foco = await pagina.evaluate(() => {
            const { tagName, textContent } = document.activeElement;
            return { tagName, textContent, contorno: getComputedStyle(document.activeElement).outlineStyle };
        });
        // O Tab anda por dentro dos controles do vídeo: conta como uma parada só.
        if (foco.tagName === 'VIDEO' && anterior === 'VIDEO') {
            passo -= 1;
            continue;
        }
        anterior = foco.tagName;
        assert.notEqual(foco.tagName, 'BODY', `o Tab ${passo + 1} de ${total} saiu da página`);
        assert.equal(foco.contorno, 'solid', `sem foco à vista em ${foco.tagName} ${foco.textContent}`);
    }
    const enderecos = await pagina.$$eval('[href], [src]', (elementos) =>
        elementos.map((elemento) => elemento.getAttribute('href') ?? elemento.getAttribute('src')));
    for (const endereco of enderecos) {
        if (endereco.startsWith('https://')) continue;
        if (endereco.startsWith('#')) assert.equal(await pagina.locator(endereco).count(), 1, `âncora ${endereco}`);
        else assert.ok((await pagina.request.get(new URL(endereco, url).href)).ok(), `link quebrado: ${endereco}`);
    }
    await contexto.close();
    return { focaveis: total, enderecos: enderecos.length };
}

/** Sem JavaScript e sem o traço: o conteúdo continua lá. */
async function conferirSemJavaScript(navegador, url) {
    for (const tela of TELAS) {
        const semJs = await abrir(navegador, url, { viewport: tela, javaScriptEnabled: false });
        assert.equal(await semJs.pagina.locator('h1').isVisible(), true);
        assert.equal(await semJs.pagina.locator('[data-mapa-oito] .trecho:visible').count(), 8);
        assert.equal(await semJs.pagina.locator('[data-controles]').isVisible(), false);
        assert.match(await semJs.pagina.locator('figcaption').first().innerText(), /aos 2,0 s/);
        assert.deepEqual(semJs.problemas, []);
        await semJs.contexto.close();
    }

    const contexto = await navegador.newContext({ viewport: TELAS[0] });
    await contexto.route('**/dados/traco.json', (rota) => rota.fulfill({ status: 500 }));
    const pagina = await contexto.newPage();
    await pagina.goto(url);
    await pagina.locator('[data-aviso][data-falha]').waitFor();
    assert.equal(await pagina.locator('[data-controles]').isVisible(), false);
    assert.equal(await pagina.locator('[data-mapa-oito] .trecho:visible').count(), 8);
    await contexto.close();
}

conferirDados();
// Os perfis temporários vão para uma pasta nossa, apagada no fim.
const temporario = mkdtempSync(join(process.platform === 'darwin' ? '/private/tmp' : tmpdir(), 'puxa-'));
process.env.TMPDIR = temporario;
/** No macOS, o Firefox procura o perfil de quem roda e pode nem abrir ("Could not find profile folder"). */
function casaDoFirefox() {
    // As pastas nascem aqui porque as que o macOS cria numa casa nova não podem ser apagadas.
    for (const pasta of ['Desktop', 'Documents', 'Downloads', 'Library/Application Support', 'Library/Caches']) {
        mkdirSync(join(temporario, pasta), { recursive: true });
    }
    return { ...process.env, HOME: temporario, CFFIXED_USER_HOME: temporario };
}
let servidor;
let navegador;
try {
    const site = await servir();
    servidor = site.servidor;
    for (const nome of pedidos.length ? pedidos : NAVEGADORES) {
        const casaPropria = nome === 'firefox' && process.platform === 'darwin';
        navegador = await playwright[nome].launch(casaPropria ? { env: casaDoFirefox() } : {});
        for (const tela of TELAS) {
            for (const tema of TEMAS) {
                for (const movimento of ['normal', 'reduzido']) {
                    await conferirTela(navegador, site.url, tela, tema, movimento);
                }
            }
            console.log(`ok  ${nome} ${navegador.version()}, ${tela.width} px: dois temas, com e sem movimento reduzido`);
        }
        await conferirSemJavaScript(navegador, site.url);
        console.log(`ok  ${nome}: sem JavaScript e sem o traço`);
        // No macOS, o Tab do WebKit pula os links por ajuste do sistema, e o do Firefox entra no vídeo de outro jeito.
        if (nome === 'chromium') {
            const { focaveis, enderecos } = await conferirTecladoELinks(navegador, site.url);
            console.log(`ok  teclado: ${focaveis} controles com foco à vista; ${enderecos} endereços conferidos`);
        }
        await navegador.close();
    }
    const arquivos = readdirSync(join(SITE, 'midia')).sort();
    assert.deepEqual([...carregadas].sort(), arquivos, 'mídia em site/midia/ que a página não carregou');
    console.log(`ok  mídias carregadas na página (${arquivos.length}), com o vídeo tocando: ${arquivos.join(', ')}`);
} finally {
    await navegador?.close();
    servidor?.closeAllConnections();
    servidor?.close();
    // Os processos auxiliares do navegador ainda gravam por um instante depois de fechar.
    rmSync(temporario, { recursive: true, force: true, maxRetries: 10, retryDelay: 300 });
}
