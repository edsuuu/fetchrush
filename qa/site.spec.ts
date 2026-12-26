import { readdirSync, readFileSync } from 'node:fs';
import { join } from 'node:path';
import { expect, test, type Page } from '@playwright/test';
import type { LocalServer } from './local-server.ts';
import { PageAudit } from './page-audit.ts';
import { Program } from './program.ts';
import { SiteServer } from './site-server.ts';

const EVIDENCE = join(Program.ROOT, 'docs/evidence');
const PHOTOS = join(import.meta.dirname, 'test-results/photos');
const ONE_LINE = '.clock, .button, .topbar nav a, .footer a';
const VIEWPORTS = [
    { width: 320, height: 568 }, { width: 375, height: 667 }, { width: 768, height: 1024 },
    { width: 1024, height: 768 }, { width: 1440, height: 900 }, { width: 1920, height: 1080 },
];
/** Só o `npm run record` regrava as imagens. Variável escrita no comando não funciona no Windows. */
const RECORDS = process.env.npm_lifecycle_event === 'record';
const RECORDED_WIDTHS = [375, 768, 1440];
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
        return this;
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
        `data-eight="${measured.seconds_8_connections}"`,
        `data-one="${measured.seconds_1_connection}"`,
        `${decimal(measured.seconds_8_connections)} s`,
        `${decimal(measured.seconds_1_connection)} s`,
        `${decimal(measured.times_faster)} vezes`,
        `arquivo de ${measured.file_mib} MiB`,
        `Medida de ${measured.date.split('-').reverse().join('/')}`,
    ]) {
        expect(page).toContain(claim);
    }
});

for (const viewport of VIEWPORTS) {
    for (const colorScheme of ['dark', 'light'] as const) {
        for (const reducedMotion of ['no-preference', 'reduce'] as const) {
            test.describe(`${viewport.width} px, ${colorScheme}, movimento ${reducedMotion}`, () => {
                test.use({ viewport, colorScheme });

                test('cabe, tem contraste e a medida anda', async ({ page, browserName }) => {
                    await page.emulateMedia({ reducedMotion });
                    const { problems } = await new Visit(page).open();
                    const time = page.locator('[data-time]');
                    await time.waitFor();
                    if (reducedMotion === 'reduce') {
                        await page.waitForTimeout(400);
                        await expect(page.locator('[data-clock]'), 'andou sem ninguém pedir').toHaveText('2,04 s');
                        await expect(page.locator('[data-button]')).toBeHidden();
                    } else {
                        await page.waitForFunction(() => Number(document.querySelector<HTMLInputElement>('[data-time]')!.value) > 0.3);
                        await page.getByRole('button', { name: 'Pausar' }).click();
                        const stopped = await time.inputValue();
                        await page.waitForTimeout(300);
                        expect(await time.inputValue(), 'o Pausar não parou').toBe(stopped);
                    }
                    await time.fill('2.05');
                    await page.evaluate(PageAudit.loadMedia);
                    const photographed = browserName === 'chromium' && reducedMotion === 'no-preference';
                    if (photographed && process.env.CI) {
                        await page.evaluate(() => scrollTo({ top: 0, behavior: 'instant' }));
                        const photo = join(PHOTOS, `${colorScheme}-${viewport.width}`);
                        await page.screenshot({ path: `${photo}-fold.png` });
                        await page.screenshot({ path: `${photo}-full.png`, fullPage: true });
                    }
                    expect(await page.evaluate(() => [...document.fonts].some((font) => font.status === 'loaded'))).toBe(true);
                    for (const link of await page.locator('.topbar nav a').all()) await expect(link).toBeVisible();
                    expect(await page.evaluate(PageAudit.overflow)).toEqual([]);
                    expect(await page.evaluate(PageAudit.lowContrast)).toEqual([]);
                    expect(await page.evaluate(PageAudit.smallTargets)).toEqual([]);
                    expect(await page.evaluate(PageAudit.brokenText, ONE_LINE)).toEqual([]);

                    if (RECORDS && photographed && RECORDED_WIDTHS.includes(viewport.width)) {
                        await page.evaluate(() => scrollTo({ top: 0, behavior: 'instant' }));
                        const folder = join(EVIDENCE, 'design');
                        if (colorScheme === 'dark') await page.screenshot({ path: join(folder, `site-fold-${viewport.width}.png`) });
                        await page.screenshot({ path: join(folder, `site-${colorScheme}-${viewport.width}.png`), fullPage: true });
                    }

                    await time.fill((await time.getAttribute('max'))!);
                    await expect(page.locator('[data-notice]')).toHaveText(/Os dois terminaram/);
                    await expect(page.locator('.map[data-map-one][data-status=completed]')).toHaveCount(1);
                    expect(await page.evaluate(PageAudit.brokenText, ONE_LINE)).toEqual([]);
                    expect(problems).toEqual([]);
                });
            });
        }
    }

    test.describe(`${viewport.width} px, sem JavaScript`, () => {
        test.use({ viewport, javaScriptEnabled: false });

        test('o conteúdo continua lá', async ({ page }) => {
            const { problems } = await new Visit(page).open();
            await expect(page.locator('h1')).toBeVisible();
            await expect(page.locator('[data-map-eight] .segment:visible')).toHaveCount(8);
            await expect(page.locator('[data-controls]')).toBeHidden();
            await expect(page.locator('figcaption').first()).toHaveText(/aos 2,0 s/);
            expect(problems).toEqual([]);
        });
    });
}

test('sem o traço, as barras mostram o quadro fixo', async ({ page }) => {
    await page.route('**/data/trace.json', (route) => route.fulfill({ status: 500 }));
    await page.goto(site.url('/'));
    await page.locator('[data-notice][data-failed]').waitFor();
    await expect(page.locator('[data-controls]')).toBeHidden();
    await expect(page.locator('[data-map-eight] .segment:visible')).toHaveCount(8);
});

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
    await page.locator('[data-time]').waitFor();
    const total = await page.locator('a[href]:visible, button:visible, input:visible, video:visible').count();
    let previous = '';
    for (let stops = 0; stops < total;) {
        await page.keyboard.press('Tab');
        const { tag, text, outline } = await page.evaluate(() => {
            const focused = document.activeElement!;
            return { tag: focused.tagName, text: focused.textContent, outline: getComputedStyle(focused).outlineStyle };
        });
        if (tag === 'VIDEO' && previous === 'VIDEO') continue;
        previous = tag;
        stops += 1;
        expect(tag, `o Tab ${stops} de ${total} saiu da página`).not.toBe('BODY');
        expect(outline, `sem foco à vista em ${tag} ${text}`).toBe('solid');
    }
    const addresses = await page.$$eval('[href], [src]', (elements) =>
        elements.map((element) => (element.getAttribute('href') ?? element.getAttribute('src'))!));
    for (const address of addresses.filter((candidate) => !candidate.startsWith('https://'))) {
        if (address.startsWith('#')) await expect(page.locator(address), address).toHaveCount(1);
        else expect((await page.request.get(site.url(`/${address}`))).ok(), `link quebrado: ${address}`).toBe(true);
    }
});
