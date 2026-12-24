import { createHash, randomBytes } from 'node:crypto';
import { existsSync, readdirSync, readFileSync, rmSync } from 'node:fs';
import { join } from 'node:path';
import { expect, test } from '@playwright/test';
import { FakeChrome, type BrowserDownload } from './fake-chrome.ts';
import { FaultServer } from './fault-server.ts';
import { FetchrushServer } from './fetchrush-server.ts';
import { LocalServer } from './local-server.ts';
import { TemporaryFolder } from './temporary-folder.ts';

const attachment = randomBytes(4096);
const loginPage = '<!doctype html><title>Entrar</title>';
const withoutCookie: string[] = [];
const chrome = new FakeChrome();
let root: string;
let fetchrush: FetchrushServer;
let faults: FaultServer;
let site: LocalServer;

test.describe.configure({ mode: 'serial' });

test.beforeAll(async () => {
    test.setTimeout(300_000);
    root = TemporaryFolder.create();
    fetchrush = await FetchrushServer.start(root);
    faults = await FaultServer.start('ubuntu-26.04-desktop-arm64.iso', 2, 4096);
    site = await LocalServer.start((request, response) => {
        if (request.url === '/report.zip') {
            response.writeHead(200, { 'Content-Type': 'text/html', 'Content-Length': loginPage.length });
            return response.end(loginPage);
        }
        if (request.url === '/attachment.bin' && !request.headers.cookie) {
            withoutCookie.push(request.url);
            return response.writeHead(403).end();
        }
        response.writeHead(200, { 'Content-Length': attachment.length });
        return response.end(attachment);
    });
    chrome.install();
    await import('../extension/background.js');
});

test.afterAll(async () => {
    site?.close();
    await faults?.stop();
    await fetchrush?.stop();
    if (root) rmSync(root, { recursive: true, force: true, maxRetries: 5 });
});

test.beforeEach(() => chrome.reset({ port: fetchrush.port, token: fetchrush.token, takeOver: true }));

test('"assumir downloads" vem desligado: o download do navegador não é tocado', async () => {
    chrome.reset({ port: fetchrush.port, token: fetchrush.token });

    await chrome.startDownload(faults.url, faults.size);

    expect(chrome.canceled).toEqual([]);
    expect(await fetchrush.list()).toEqual([]);
});

test('o anexo que exige cookie fica com o navegador', async () => {
    await chrome.startDownload(site.url('/attachment.bin'), attachment.length);

    expect(chrome.canceled).toEqual([]);
    expect(withoutCookie, 'o Fetchrush pediu o arquivo, sem a sessão').toEqual(['/attachment.bin']);
    expect(await fetchrush.list()).toEqual([]);
    expect(chrome.badge).toBe('!');
    expect(chrome.title).toMatch(/navegador continua.*403/);
});

const doubts: Record<string, () => [string, number, Partial<BrowserDownload>?]> = {
    'tamanho diferente': () => [faults.url, faults.size + 1],
    'tamanho que o navegador não sabe': () => [faults.url, -1],
    'tamanho zero': () => [faults.url, 0],
    'página no lugar do arquivo': () => [site.url('/report.zip'), loginPage.length],
    'endereço blob:': () => [`blob:${site.url('/abc')}`, 10],
    'endereço data:': () => ['data:text/plain,abc', 3],
    'download que já acabou': () => [faults.url, faults.size, { state: 'complete' }],
};
for (const [doubt, download] of Object.entries(doubts)) {
    test(`na dúvida o navegador continua: ${doubt}`, async () => {
        await chrome.startDownload(...download());

        expect(chrome.canceled).toEqual([]);
        expect(await fetchrush.list()).toEqual([]);
    });
}

test('com o Fetchrush fora do ar ou o token errado o navegador continua', async () => {
    for (const setting of [{ port: await LocalServer.freePort() }, { token: 'errado' }, { token: '' }]) {
        chrome.reset({ port: fetchrush.port, token: fetchrush.token, takeOver: true, ...setting });

        await chrome.startDownload(faults.url, faults.size);

        expect(chrome.canceled, JSON.stringify(setting)).toEqual([]);
        expect(chrome.badge).toBe('!');
    }
    expect(await fetchrush.list()).toEqual([]);
});

test('outro programa na porta, respondendo 200, não faz o navegador cancelar', async () => {
    const other = await LocalServer.start((_, response) => response.end('{"ids":[1]}'));
    chrome.reset({ port: other.port, token: fetchrush.token, takeOver: true });
    try {
        await chrome.startDownload(faults.url, faults.size);
    } finally {
        other.close();
    }
    expect(chrome.canceled).toEqual([]);
});

test('com o mesmo tamanho o Fetchrush assume, o navegador cancela e o arquivo chega inteiro', async () => {
    const id = await chrome.startDownload(faults.url, faults.size);

    expect(chrome.canceled).toEqual([id]);
    const { status } = await fetchrush.finished(faults.url);
    expect(status.type, status.reason).toBe('completed');
    expect(createHash('sha256').update(readFileSync(status.path)).digest('hex')).toBe(faults.sha);
});

test('o menu de contexto "Baixar com Fetchrush" manda o link para a fila', async () => {
    await chrome.installed.dispatch();
    expect(chrome.menus.map(({ title, contexts }) => [title, contexts])).toEqual([['Baixar com Fetchrush', ['link']]]);
    chrome.reset({ port: fetchrush.port, token: fetchrush.token, takeOver: false });

    await chrome.clickMenu(site.url('/data.bin'));

    expect(chrome.badge).toBe('ok');
    const { status } = await fetchrush.finished(site.url('/data.bin'));
    expect(status.type, status.reason).toBe('completed');
    expect(readFileSync(join(fetchrush.folder, 'data.bin'))).toEqual(attachment);
});

test('pelo menu, página de login vira erro e não vira report.zip', async () => {
    await chrome.clickMenu(site.url('/report.zip'));

    const { status } = await fetchrush.finished(site.url('/report.zip'));
    expect(status.type).toBe('error');
    expect(status.reason).toMatch(/o servidor devolveu uma página/);
    expect(existsSync(join(fetchrush.folder, 'report.zip'))).toBe(false);
    expect(readdirSync(fetchrush.folder).filter((name) => name.startsWith('report'))).toEqual([]);
});

test('pelo menu, com o Fetchrush fora do ar, a pessoa fica sabendo', async () => {
    chrome.reset({ port: await LocalServer.freePort(), token: fetchrush.token });

    await chrome.clickMenu(site.url('/data.bin'));

    expect(chrome.badge).toBe('!');
    expect(chrome.title).toMatch(/não recebeu o link/);
});
