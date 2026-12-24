import { createHash, randomBytes } from 'node:crypto';
import { readFileSync, rmSync } from 'node:fs';
import { join } from 'node:path';
import { chromium, expect, test, type BrowserContext, type Download } from '@playwright/test';
import { FaultServer } from './fault-server.ts';
import { FetchrushServer } from './fetchrush-server.ts';
import { LocalServer } from './local-server.ts';
import { Program } from './program.ts';
import { TemporaryFolder } from './temporary-folder.ts';

const EXTENSION = join(Program.ROOT, 'extension');
const small = randomBytes(4096);
const attachment = randomBytes(256 * 1024);
const withoutCookie: string[] = [];
let root: string;
let fetchrush: FetchrushServer;
let faults: FaultServer;
let site: LocalServer;
let context: BrowserContext;

class Files {
    static sha(path: string): string {
        return createHash('sha256').update(readFileSync(path)).digest('hex');
    }

    static async download(url: string): Promise<Download> {
        const page = await context.newPage();
        const started = page.waitForEvent('download');
        await page.goto(url).catch(() => {});
        return started;
    }
}

test.beforeAll(async () => {
    test.setTimeout(300_000);
    root = TemporaryFolder.create();
    fetchrush = await FetchrushServer.start(root);
    faults = await FaultServer.start('ubuntu-26.04-desktop-arm64.iso', 8, 1024);
    site = await LocalServer.start(async (request, response) => {
        if (request.url === '/login') {
            response.writeHead(200, { 'Content-Type': 'text/html', 'Set-Cookie': 'session=1; Path=/' });
            return response.end('<!doctype html><title>Entrou</title>');
        }
        const wantsAttachment = request.url === '/attachment.bin';
        if (wantsAttachment && !request.headers.cookie?.includes('session=1')) {
            withoutCookie.push(request.url);
            return response.writeHead(403).end();
        }
        const body = wantsAttachment ? attachment : small;
        response.writeHead(200, {
            'Content-Type': 'application/octet-stream',
            'Content-Disposition': `attachment; filename="${request.url.slice(1)}"`,
            'Content-Length': body.length,
        });
        response.write(body.subarray(0, body.length / 2));
        await new Promise((resolve) => setTimeout(resolve, wantsAttachment ? 1500 : 0));
        return response.end(body.subarray(body.length / 2));
    });
    context = await chromium.launchPersistentContext(join(root, 'profile'), {
        channel: 'chromium',
        args: [`--disable-extensions-except=${EXTENSION}`, `--load-extension=${EXTENSION}`],
    });
});

test.afterAll(async () => {
    await context?.close();
    site?.close();
    await faults?.stop();
    await fetchrush?.stop();
    if (root) rmSync(root, { recursive: true, force: true, maxRetries: 10, retryDelay: 300 });
});

test('no navegador de verdade: opções, dúvida, troca e API fora do ar', async () => {
    test.setTimeout(180_000);
    const worker = context.serviceWorkers()[0] ?? await context.waitForEvent('serviceworker');
    const options = await context.newPage();
    await options.goto(`chrome-extension://${new URL(worker.url()).host}/options.html`);

    await test.step('as opções nascem com a porta de fábrica e conectam na API', async () => {
        await expect(options.getByLabel('Porta')).toHaveValue('4260');
        await expect(options.getByLabel('Assumir downloads')).not.toBeChecked();
        await options.getByLabel('Porta').fill(String(fetchrush.port));
        await options.getByLabel('Token').fill(fetchrush.token);
        await options.getByRole('button', { name: 'Salvar e testar a conexão' }).click();
        await expect(options.getByRole('status').first()).toHaveText(/^Conectado ao Fetchrush /);
    });

    await test.step('"assumir downloads" desligado: o navegador baixa e o Fetchrush não entra', async () => {
        const download = await Files.download(site.url('/small.bin'));
        expect(await download.failure()).toBeNull();
        await options.waitForTimeout(1000);
        expect(await fetchrush.list()).toEqual([]);
    });

    await options.getByLabel('Assumir downloads').check();
    await expect.poll(() => options.evaluate('chrome.storage.local.get("takeOver").then((saved) => saved.takeOver)')).toBe(true);

    await test.step('anexo que exige cookie: a API recusa e o navegador conclui', async () => {
        const login = await context.newPage();
        await login.goto(site.url('/login'));
        const download = await Files.download(site.url('/attachment.bin'));
        expect(await download.failure()).toBeNull();
        expect(withoutCookie, 'o Fetchrush pediu o anexo sem a sessão e recebeu 403').toHaveLength(1);
        expect(await fetchrush.list()).toEqual([]);
        expect(readFileSync(await download.path())).toEqual(attachment);
    });

    await test.step('o navegador cancela o dele e o Fetchrush entrega o arquivo inteiro', async () => {
        const download = await Files.download(faults.url);
        expect(await download.failure()).toBe('canceled');
        const { status, expected_size } = await fetchrush.finished(faults.url);
        expect(status.type, status.reason).toBe('completed');
        expect(expected_size).toBe(faults.size);
        expect(Files.sha(status.path)).toBe(faults.sha);
    });

    await test.step('com a API fora do ar o navegador conclui', async () => {
        await fetchrush.stop();
        const download = await Files.download(faults.url);
        expect(await download.failure()).toBeNull();
        expect(Files.sha(await download.path())).toBe(faults.sha);
    });
});
