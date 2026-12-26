import { readdirSync, readFileSync } from 'node:fs';
import { join } from 'node:path';
import { pathToFileURL } from 'node:url';
import { expect, test, type Locator, type Page } from '@playwright/test';
import type { LocalServer } from './local-server.ts';
import { PageAudit } from './page-audit.ts';
import { Program } from './program.ts';
import { SiteServer } from './site-server.ts';

const PHOTOS = join(import.meta.dirname, 'test-results/photos');
const ONE_LINE = '.item > :not(.bar, .clock), .button, .time';
const FINISHED = {
    eight: ['concluído com 8 conexões', '4,30 s'],
    one: ['concluído com 1 conexão', '32,51 s'],
    drop: ['concluído após a queda', '100%'],
    change: ['concluído, arquivo novo', '100%'],
    short: ['com erro: veio incompleto', '74%'],
};
const VIEWPORTS = [
    { width: 320, height: 568 }, { width: 375, height: 667 }, { width: 768, height: 1024 },
    { width: 1024, height: 768 }, { width: 1440, height: 900 }, { width: 1920, height: 1080 },
];
let site: LocalServer;

class Visit {
    readonly problems: string[] = [];

    constructor(readonly page: Page) {
        page.on('console', (message) => message.type() === 'error' && this.problems.push(message.text()));
        page.on('pageerror', (error) => this.problems.push(error.message));
        page.on('response', (response) => response.status() >= 400 && this.problems.push(`${response.status()} ${response.url()}`));
    }

    async open(): Promise<this> {
        await this.page.goto(site.url('/'));
        await this.page.locator('html[data-shelf=ready]').waitFor();
        return this;
    }

    /** O download mais novo, que fica por último na prateleira. */
    get download(): Locator {
        return this.page.locator('.item').last();
    }

    link(name: string): Locator {
        return this.page.locator(`a[data-case="${name}"]`).first();
    }

    async photo(name: string): Promise<void> {
        if (process.env.CI) await this.page.screenshot({ path: join(PHOTOS, `${name}.png`) });
    }

    /** A janela cresce até a altura da página, para a prateleira sair no rodapé e não no meio do texto.
        Os controles do vídeo saem só na foto: o Chromium desenha neles o círculo de carregando. */
    async wholePage(name: string): Promise<void> {
        if (!process.env.CI) return;
        const viewport = this.page.viewportSize()!;
        const height = await this.page.evaluate(() => document.documentElement.scrollHeight);
        await this.page.setViewportSize({ width: viewport.width, height });
        const video = this.page.locator('video');
        await video.evaluate((element: HTMLVideoElement) => { element.controls = false; });
        await this.photo(name);
        await video.evaluate((element: HTMLVideoElement) => { element.controls = true; });
        await this.page.setViewportSize(viewport);
    }

    async audit(moment: string): Promise<void> {
        expect(await this.page.evaluate(PageAudit.overflow), moment).toEqual([]);
        expect(await this.page.evaluate(PageAudit.lowContrast), moment).toEqual([]);
        expect(await this.page.evaluate(PageAudit.smallTargets), moment).toEqual([]);
        expect(await this.page.evaluate(PageAudit.brokenText, ONE_LINE), moment).toEqual([]);
    }
}

test.beforeAll(async () => {
    site = await SiteServer.start();
});

test.afterAll(() => site?.close());

test('a página diz o que foi medido', ({ browserName }) => {
    test.skip(browserName !== 'chromium', 'não depende do navegador');
    const read = (path: string) => readFileSync(join(Program.ROOT, path), 'utf8');
    for (const name of ['trace.json', 'measurements.json']) {
        expect(read(`site/data/${name}`), `site/data/${name} está velho`).toBe(read(`docs/evidence/${name}`));
    }
    const measured = JSON.parse(read('docs/evidence/measurements.json'));
    const page = read('site/index.html');
    const decimal = (value: number) => value.toFixed(2).replace('.', ',');
    for (const claim of [
        `${decimal(measured.seconds_8_connections)} s`,
        `${decimal(measured.seconds_1_connection)} s`,
        `${decimal(measured.times_faster)} vezes`,
        `arquivo de ${measured.file_mib} MiB`,
        `medida de ${measured.date.split('-').reverse().join('/')}`,
    ]) {
        expect(page).toContain(claim);
    }
    const written = [...page.matchAll(/class="(?:time|clock)"[^>]*>([^<]+)</g)].map(([, time]) => time);
    const times = [measured.seconds_8_connections, measured.seconds_1_connection].map((value) => `${decimal(value)} s`);
    expect(written.filter((time) => !times.includes(time)), 'tempo que não foi medido').toEqual([]);
});

for (const viewport of VIEWPORTS) {
    for (const colorScheme of ['dark', 'light'] as const) {
        for (const reducedMotion of ['no-preference', 'reduce'] as const) {
            test.describe(`${viewport.width} px, ${colorScheme}, movimento ${reducedMotion}`, () => {
                test.use({ viewport, colorScheme });

                test('cabe, tem contraste e a prateleira pega o download', async ({ page, browserName }) => {
                    await page.emulateMedia({ reducedMotion });
                    const visit = await new Visit(page).open();
                    const photographed = browserName === 'chromium' && reducedMotion === 'no-preference';
                    const photo = `${colorScheme}-${viewport.width}`;
                    await page.evaluate(PageAudit.loadMedia);
                    expect(await page.evaluate(() => document.fonts.check('italic 800 20px Kanit') && document.fonts.check('italic 700 20px Kanit')
                        && [...document.fonts].filter((font) => font.family.includes('Kanit') && font.status === 'loaded').length)).toBe(2);
                    await visit.audit('parada');
                    expect(await page.evaluate(PageAudit.poorLayout)).toEqual([]);
                    if (photographed) {
                        await visit.photo(`${photo}-fold`);
                        await visit.wholePage(`${photo}-full`);
                        await page.evaluate(() => scrollTo({ top: document.body.scrollHeight, behavior: 'instant' }));
                        await visit.photo(`${photo}-end`);
                        await page.evaluate(() => scrollTo({ top: 0, behavior: 'instant' }));
                    }

                    if (reducedMotion === 'no-preference') {
                        await visit.link('eight').click();
                        await expect(visit.download).toHaveAttribute('data-status', 'downloading');
                        await visit.audit('baixando');
                        if (photographed) await visit.photo(`${photo}-downloading`);
                        await expect(visit.download).toHaveAttribute('data-status', 'completed');
                        await expect(visit.download.locator('.clock')).toHaveText('4,30 s');
                        const [linkLines, textLines] = await visit.link('eight').evaluate((link) => {
                            const range = document.createRange();
                            range.selectNodeContents(link);
                            return [link, range].map((part) => part.getClientRects().length);
                        });
                        expect(linkLines, 'o sinal de concluído caiu sozinho na linha de baixo').toBe(textLines);
                    } else {
                        for (const [name, [state, clock]] of Object.entries(FINISHED)) {
                            await visit.link(name).click();
                            await expect(visit.download.locator('.state')).toHaveText(state, { timeout: 500 });
                            await expect(visit.download.locator('.clock')).toHaveText(clock);
                            await visit.audit(state);
                        }
                    }
                    expect(visit.problems).toEqual([]);
                });
            });
        }
    }

    test.describe(`${viewport.width} px, sem JavaScript`, () => {
        test.use({ viewport, javaScriptEnabled: false });

        test('o conteúdo continua lá', async ({ page }) => {
            const { problems } = new Visit(page);
            await page.goto(site.url('/'));
            await expect(page.locator('h1')).toBeVisible();
            await expect(page.locator('.item .segment:visible')).toHaveCount(8);
            await expect(page.locator('.shelf')).toContainText('concluído com 8 conexões');
            await expect(page.locator('.clock')).toHaveText('4,30 s');
            await expect(page.locator('.shelf .button')).toBeHidden();
            expect(problems).toEqual([]);
        });
    });
}

for (const width of [320, 375, 1440]) {
    test.describe(`prateleira em ${width} px`, () => {
        test.use({ viewport: { width, height: 800 }, colorScheme: width === 1440 ? 'light' : 'dark' });

        test('derrubar a rede: um trecho cai, retoma e o download conclui', async ({ page, browserName }) => {
            const visit = await new Visit(page).open();
            await visit.link('eight').click();
            await expect(visit.download).toHaveAttribute('data-status', 'downloading');
            const button = page.getByRole('button', { name: 'Derrubar a rede' });
            const spare = await button.evaluate((element) => {
                const text = document.createRange();
                text.selectNodeContents(element);
                return (element.clientWidth - text.getBoundingClientRect().width) / 2;
            });
            expect(spare, 'o texto encosta na borda do botão').toBeGreaterThanOrEqual(8);
            await button.click();
            await expect(visit.download.locator('.state')).toHaveText('trecho 5 caiu');
            await expect(visit.download.locator('.segment[data-status=fallen]')).toHaveCount(1);
            if (browserName === 'chromium') await visit.photo(`shelf-${width}-fallen`);
            await expect(visit.download.locator('.state')).toHaveText('trecho 5 retomando');
            if (browserName === 'chromium') await visit.photo(`shelf-${width}-resuming`);
            await expect(visit.download.locator('.state')).toHaveText('concluído após a queda');
            await expect(visit.download.locator('.clock'), 'tempo que não foi medido').toHaveText('100%');
        });

        test('trocar o arquivo no servidor: recomeça e conclui', async ({ page, browserName }) => {
            const visit = await new Visit(page).open();
            await visit.link('change').click();
            const states = await visit.download.locator('.state').evaluate((state) => new Promise<string[]>((resolve) => {
                const seen = [state.textContent!];
                new MutationObserver(() => {
                    seen.push(state.textContent!);
                    if (state.textContent!.startsWith('concluído')) resolve(seen);
                }).observe(state, { childList: true });
            }));
            expect(states.slice(-3)).toEqual(['baixando em 8 trechos', 'recomeçou: arquivo mudou', 'concluído, arquivo novo']);
            await visit.link('change').click();
            await expect(visit.download).toHaveAttribute('data-status', 'restarted');
            await visit.audit('recomeçou');
            if (browserName === 'chromium') await visit.photo(`shelf-${width}-restarted`);
        });

        test('servidor que entrega menos: para com erro', async ({ page, browserName }) => {
            const visit = await new Visit(page).open();
            await visit.link('short').click();
            await expect(visit.download.locator('.state')).toHaveText('com erro: veio incompleto');
            if (browserName === 'chromium') await visit.photo(`shelf-${width}-error`);
        });

        test('uma conexão é um trecho só, e oito ficam ao lado ou no lugar dela', async ({ page, browserName }) => {
            const visit = await new Visit(page).open();
            await visit.link('one').click();
            await expect(visit.download.locator('.state')).toHaveText('baixando em 1 trecho');
            await expect(visit.download.locator('.segment')).toHaveCount(1);
            await visit.link('eight').click();
            await expect(page.locator('.item')).toHaveCount(2);
            await expect(page.locator('.item:visible')).toHaveCount(width === 1440 ? 2 : 1);
            const boxes = await visit.download.locator('.segment').evaluateAll((segments) => segments.map((segment) => {
                const { top, width: size } = segment.getBoundingClientRect();
                return { top: Math.round(top), size: Math.round(size) };
            }));
            const rows = [...new Set(boxes.map(({ top }) => top))].map((top) => boxes.filter((box) => box.top === top).length);
            expect(rows).toEqual(width === 1440 ? [8] : [4, 4]);
            await visit.audit('dois downloads');
            await expect(visit.download).toHaveAttribute('data-status', 'completed');
            if (browserName === 'chromium') await visit.photo(`shelf-${width}-two`);
        });
    });
}

test('sem o traço, a prateleira mostra o resultado medido e os links levam aos dados', async ({ page }) => {
    await page.route('**/data/trace.json', (route) => route.fulfill({ status: 500 }));
    await page.goto(site.url('/'));
    await expect(page.locator('.clock')).toHaveText('4,30 s');
    await expect(page.locator('.shelf .button')).toBeHidden();
    await page.locator('a[data-case=one]').first().click();
    await expect(page).toHaveURL(/measurements\.json$/);
});

test('as letras são a Kanit e a do sistema', async ({ page }) => {
    await new Visit(page).open();
    const families = await page.$$eval('body, body *', (elements) => [...new Set(elements.map((element) => getComputedStyle(element).fontFamily))]);
    expect(families.filter((family) => /shoulders|plex/i.test(family))).toEqual([]);
    expect(await page.locator('h1').evaluate((title) => getComputedStyle(title).fontFamily)).toContain('Kanit');
});

for (const width of [375, 1440]) {
    test(`design system em ${width} px`, async ({ page, browserName }) => {
        await page.setViewportSize({ width, height: 900 });
        for (const colorScheme of ['light', 'dark'] as const) {
            await page.emulateMedia({ colorScheme });
            await page.goto(pathToFileURL(join(Program.ROOT, 'docs/design-system.html')).href);
            await expect(page.locator('.item')).toHaveCount(7);
            expect(await page.evaluate(PageAudit.overflow)).toEqual([]);
            expect(await page.evaluate(PageAudit.lowContrast)).toEqual([]);
            if (process.env.CI && browserName === 'chromium') {
                await page.screenshot({ path: join(PHOTOS, `design-system-${colorScheme}-${width}.png`), fullPage: true });
            }
        }
    });
}

test('toda mídia de site/media é carregada pela página', async ({ page }) => {
    const loaded = new Set<string>();
    for (const colorScheme of ['dark', 'light'] as const) {
        await page.emulateMedia({ colorScheme });
        await new Visit(page).open();
        for (const media of await page.evaluate(PageAudit.loadMedia)) loaded.add(media);
    }
    expect([...loaded].sort()).toEqual(readdirSync(join(SiteServer.FOLDER, 'media')).sort());
});

test('tudo por Tab, com o foco à vista, e todo link leva a algum lugar', async ({ page, browserName }) => {
    test.skip(browserName !== 'chromium', 'no macOS o Tab do WebKit pula os links e o do Firefox entra no vídeo');
    await page.setViewportSize({ width: 1440, height: 900 });
    await page.emulateMedia({ reducedMotion: 'reduce' });
    await new Visit(page).open();
    const total = await page.locator('a[href]:visible, button:visible, input:visible, video:visible').count();
    let previous = '';
    for (let stops = 0; stops < total;) {
        await page.keyboard.press('Tab');
        const { tag, text, outline, hidden } = await page.evaluate(() => {
            const focused = document.activeElement!;
            const { top, bottom, height } = focused.getBoundingClientRect();
            const shelf = document.querySelector('.shelf')!;
            const limit = shelf.getBoundingClientRect().top;
            return {
                tag: focused.tagName,
                text: focused.textContent,
                outline: getComputedStyle(focused).outlineStyle,
                hidden: !shelf.contains(focused) && (height < limit ? bottom > limit : top > limit / 2),
            };
        });
        if (tag === 'VIDEO' && previous === 'VIDEO') continue;
        previous = tag;
        stops += 1;
        expect(tag, `o Tab ${stops} de ${total} saiu da página`).not.toBe('BODY');
        expect(outline, `sem foco à vista em ${tag} ${text}`).toBe('solid');
        expect(hidden, `foco atrás da prateleira em ${tag} ${text}`).toBe(false);
    }
    const addresses = await page.$$eval('[href], [src]', (elements) =>
        elements.map((element) => (element.getAttribute('href') ?? element.getAttribute('src'))!));
    for (const address of addresses.filter((candidate) => !candidate.startsWith('https://'))) {
        if (address.startsWith('#')) await expect(page.locator(address), address).toHaveCount(1);
        else expect((await page.request.get(site.url(`/${address}`))).ok(), `link quebrado: ${address}`).toBe(true);
    }
});

test('Tab e Enter disparam cada caso', async ({ page, browserName }) => {
    test.skip(browserName !== 'chromium', 'no macOS o Tab do WebKit pula os links');
    await page.emulateMedia({ reducedMotion: 'reduce' });
    const visit = await new Visit(page).open();
    const played = new Set<string>();
    for (let stops = 0; stops < 40 && played.size < Object.keys(FINISHED).length; stops += 1) {
        await page.keyboard.press('Tab');
        const name = await page.evaluate(() => (document.activeElement as HTMLElement).dataset.case);
        if (!name) continue;
        await page.keyboard.press('Enter');
        await expect(visit.download.locator('.state')).toHaveText(FINISHED[name as keyof typeof FINISHED][0]);
        played.add(name);
    }
    expect([...played].sort()).toEqual(Object.keys(FINISHED).sort());
});
