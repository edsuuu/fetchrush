// A extensão com um `chrome` de mentira, falando com a API de verdade.
import assert from 'node:assert/strict';
import { createHash, randomBytes } from 'node:crypto';
import { existsSync, readdirSync, readFileSync, rmSync } from 'node:fs';
import { join } from 'node:path';
import { after, before, beforeEach, test } from 'node:test';
import { portaLivre, servidor, subirFalhas, subirPuxa, temporario } from './comum.mjs';

function evento() {
    const ouvintes = [];
    return {
        addListener: (ouvinte) => ouvintes.push(ouvinte),
        disparar: (...argumentos) => Promise.all(ouvintes.map((ouvinte) => ouvinte(...argumentos))),
    };
}

const guardado = {};
const cancelados = [];
const menus = [];
const selo = { texto: '', titulo: '' };

globalThis.chrome = {
    runtime: { onInstalled: evento(), openOptionsPage: () => {} },
    storage: { local: { get: async (padrao) => ({ ...padrao, ...guardado }) } },
    downloads: { onCreated: evento(), cancel: async (id) => cancelados.push(id) },
    contextMenus: {
        onClicked: evento(),
        removeAll: (depois) => {
            menus.length = 0;
            depois();
        },
        create: (menu) => menus.push(menu),
    },
    action: {
        onClicked: evento(),
        setBadgeText: ({ text }) => (selo.texto = text),
        setTitle: ({ title }) => (selo.titulo = title),
    },
};

const anexo = randomBytes(4096);
const pagina = '<!doctype html><title>Entrar</title>';
const semCookie = [];
let raiz, puxa, falhas, site;

before(async () => {
    raiz = temporario();
    puxa = await subirPuxa(raiz);
    falhas = await subirFalhas('ubuntu-26.04-desktop-arm64.iso', 2, 4096);
    site = await servidor((pedido, resposta) => {
        if (pedido.url === '/relatorio.zip') {
            resposta.writeHead(200, { 'Content-Type': 'text/html', 'Content-Length': pagina.length });
            return resposta.end(pagina);
        }
        if (pedido.url === '/anexo.bin' && !pedido.headers.cookie) {
            semCookie.push(pedido.url);
            return resposta.writeHead(403).end();
        }
        resposta.writeHead(200, { 'Content-Length': anexo.length });
        resposta.end(anexo);
    });
    await import('../fundo.js');
});

after(async () => {
    site?.fechar();
    await falhas?.parar();
    await puxa?.parar();
    if (raiz) rmSync(raiz, { recursive: true, force: true });
});

beforeEach(() => {
    Object.assign(guardado, { porta: puxa.porta, token: puxa.token, assumir: true });
    cancelados.length = 0;
    Object.assign(selo, { texto: '', titulo: '' });
});

let ultimo = 0;

/** O que o Chrome entrega em `downloads.onCreated`. */
function baixando(url, totalBytes) {
    return { id: ++ultimo, url, finalUrl: url, totalBytes, state: 'in_progress' };
}

const criar = (item) => chrome.downloads.onCreated.disparar(item);
const clicar = (linkUrl) => chrome.contextMenus.onClicked.disparar({ menuItemId: 'puxa', linkUrl });

test('"assumir downloads" vem desligado: o download do navegador não é tocado', async () => {
    delete guardado.assumir;

    await criar(baixando(falhas.url, falhas.tamanho));

    assert.deepEqual(cancelados, []);
    assert.deepEqual(await puxa.lista(), []);
});

test('o anexo que exige cookie fica com o navegador', async () => {
    await criar(baixando(site.url('/anexo.bin'), anexo.length));

    assert.deepEqual(cancelados, []);
    assert.deepEqual(semCookie, ['/anexo.bin'], 'o Puxa pediu o arquivo, sem a sessão');
    assert.deepEqual(await puxa.lista(), []);
    assert.equal(selo.texto, '!');
    assert.match(selo.titulo, /navegador continua.*403/);
});

test('em qualquer dúvida o navegador continua', async () => {
    const casos = {
        'tamanho diferente': baixando(falhas.url, falhas.tamanho + 1),
        'tamanho que o navegador não sabe': baixando(falhas.url, -1),
        'tamanho zero': baixando(falhas.url, 0),
        'página no lugar do arquivo': baixando(site.url('/relatorio.zip'), pagina.length),
        'endereço blob:': baixando(`blob:${site.url('/abc')}`, 10),
        'endereço data:': baixando('data:text/plain,abc', 3),
        'download que já acabou': { ...baixando(falhas.url, falhas.tamanho), state: 'complete' },
    };
    for (const [caso, item] of Object.entries(casos)) {
        await criar(item);
        assert.deepEqual(cancelados, [], caso);
    }
    assert.deepEqual(await puxa.lista(), []);
});

test('com o Puxa fora do ar ou o token errado o navegador continua', async () => {
    for (const ajuste of [{ porta: await portaLivre() }, { token: 'errado' }, { token: '' }]) {
        Object.assign(guardado, { porta: puxa.porta, token: puxa.token }, ajuste);

        await criar(baixando(falhas.url, falhas.tamanho));

        assert.deepEqual(cancelados, [], JSON.stringify(ajuste));
        assert.equal(selo.texto, '!');
    }
    assert.deepEqual(await puxa.lista(), []);
});

test('outro programa na porta, respondendo 200, não faz o navegador cancelar', async () => {
    const outro = await servidor((pedido, resposta) => resposta.end('{"ids":[1]}'));
    guardado.porta = outro.porta;
    try {
        await criar(baixando(falhas.url, falhas.tamanho));
    } finally {
        outro.fechar();
    }
    assert.deepEqual(cancelados, []);
});

test('com o mesmo tamanho o Puxa assume, o navegador cancela e o arquivo chega inteiro', async () => {
    const item = baixando(falhas.url, falhas.tamanho);

    await criar(item);

    assert.deepEqual(cancelados, [item.id]);
    const download = await puxa.acabar(falhas.url);
    assert.equal(download.situacao.tipo, 'concluido');
    assert.equal(createHash('sha256').update(readFileSync(download.situacao.caminho)).digest('hex'), falhas.sha);
});

test('o menu de contexto "Baixar com Puxa" manda o link para a fila', async () => {
    await chrome.runtime.onInstalled.disparar();
    assert.deepEqual(menus.map(({ title, contexts }) => [title, contexts]), [['Baixar com Puxa', ['link']]]);
    guardado.assumir = false;

    await clicar(site.url('/dados.bin'));

    assert.equal(selo.texto, 'ok');
    const download = await puxa.acabar(site.url('/dados.bin'));
    assert.equal(download.situacao.tipo, 'concluido');
    assert.deepEqual(readFileSync(join(puxa.destino, 'dados.bin')), anexo);
});

test('pelo menu, página de login vira erro e não vira relatorio.zip', async () => {
    await clicar(site.url('/relatorio.zip'));

    const { situacao } = await puxa.acabar(site.url('/relatorio.zip'));
    assert.equal(situacao.tipo, 'erro');
    assert.match(situacao.motivo, /o servidor devolveu uma página/);
    assert.equal(existsSync(join(puxa.destino, 'relatorio.zip')), false);
    assert.equal(readdirSync(puxa.destino).some((nome) => nome.startsWith('relatorio')), false);
});

test('pelo menu, com o Puxa fora do ar, a pessoa fica sabendo', async () => {
    guardado.porta = await portaLivre();

    await clicar(site.url('/dados.bin'));

    assert.equal(selo.texto, '!');
    assert.match(selo.titulo, /não recebeu o link/);
});
