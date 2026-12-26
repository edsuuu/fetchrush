import { mkdirSync } from 'node:fs';
import { join } from 'node:path';
import { defineConfig } from '@playwright/test';

const home = join(import.meta.dirname, 'test-results', 'firefox-home');
for (const folder of ['Desktop', 'Documents', 'Downloads', 'Library/Application Support', 'Library/Caches']) {
    mkdirSync(join(home, folder), { recursive: true });
}
const firefoxHome = process.platform === 'darwin' ? { env: { ...process.env, HOME: home, CFFIXED_USER_HOME: home } } : {};

export default defineConfig({
    fullyParallel: true,
    forbidOnly: Boolean(process.env.CI),
    workers: 2,
    timeout: 60_000,
    reporter: 'list',
    outputDir: 'test-results/output',
    use: { locale: 'pt-BR' },
    projects: [
        { name: 'extension-api', testMatch: 'extension-api.spec.ts' },
        { name: 'extension', testMatch: 'extension.spec.ts' },
        { name: 'chromium', testMatch: 'site.spec.ts', use: { browserName: 'chromium' } },
        { name: 'firefox', testMatch: 'site.spec.ts', use: { browserName: 'firefox', launchOptions: firefoxHome } },
        { name: 'webkit', testMatch: 'site.spec.ts', use: { browserName: 'webkit' } },
    ],
});
