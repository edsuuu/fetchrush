import { execFileSync } from 'node:child_process';
import { mkdtempSync, readFileSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { join } from 'node:path';
import { test, webkit } from '@playwright/test';
import { LocalServer } from './local-server.ts';
import { SiteServer } from './site-server.ts';

test('sonda do vídeo', async ({ browserName }) => {
    test.skip(browserName !== 'webkit');
    test.setTimeout(400_000);
    execFileSync('sudo', ['apt-get', 'install', '-y', 'ffmpeg'], { stdio: 'ignore' });
    const folder = mkdtempSync(join(tmpdir(), 'fetchrush-'));
    const original = join(SiteServer.FOLDER, 'media/fetchrush.mp4');
    const silence = ['-f', 'lavfi', '-i', 'anullsrc=r=48000:cl=stereo', '-shortest', '-c:a', 'aac'];
    const variants: Record<string, string[]> = {
        original: ['-i', original, '-c', 'copy'],
        fps30: ['-i', original, '-r', '30'],
        audio: ['-i', original, ...silence, '-c:v', 'copy'],
        small: ['-i', original, '-vf', 'scale=640:-2', '-r', '30'],
    };
    for (const [name, options] of Object.entries(variants)) {
        execFileSync('ffmpeg', ['-v', 'error', ...options, '-movflags', '+faststart', join(folder, `${name}.mp4`)]);
    }
    const server = await LocalServer.start((request, response) => {
        const name = request.url!.slice(1);
        if (!name.endsWith('.mp4')) return response.writeHead(200, { 'Content-Type': 'text/html' }).end(
            `<!doctype html><div style="height:${name.includes('far') ? 3000 : 0}px"></div><video muted playsinline preload="metadata" width="640" src="/${name.split('-')[0]}.mp4"></video>`);
        const content = readFileSync(join(folder, name));
        const range = /^bytes=(\d+)-(\d*)$/.exec(request.headers.range ?? '');
        const headers = { 'Content-Type': 'video/mp4', 'Accept-Ranges': 'bytes' };
        if (!range) return response.writeHead(200, { ...headers, 'Content-Length': content.length }).end(content);
        const start = Number(range[1]);
        const end = Math.min(Number(range[2] || Infinity), content.length - 1);
        return response.writeHead(206, { ...headers, 'Content-Length': end - start + 1, 'Content-Range': `bytes ${start}-${end}/${content.length}` }).end(content.subarray(start, end + 1));
    });
    const lines: string[] = [];
    const browser = await webkit.launch({
        env: { ...process.env, GST_DEBUG: '2' } as Record<string, string>,
        logger: { isEnabled: (name) => name === 'browser', log: (_name, _severity, message) => void lines.push(String(message)) },
    });
    for (const name of ['original', 'original-far', 'fps30', 'audio', 'small']) {
        const page = await browser.newPage();
        await page.goto(server.url(`/${name}`));
        lines.length = 0;
        const result = await page.evaluate(async () => {
            const video = document.querySelector('video')!;
            const samples: number[] = [];
            const played = await Promise.race([video.play().then(() => 'tocou', String), new Promise((resolve) => setTimeout(resolve, 5000, 'play() preso'))]);
            for (let count = 0; count < 12; count++) {
                await new Promise((resolve) => setTimeout(resolve, 500));
                samples.push(video.currentTime);
            }
            const { readyState, paused, videoWidth } = video;
            const { totalVideoFrames, droppedVideoFrames } = video.getVideoPlaybackQuality();
            return { played, samples, readyState, paused, videoWidth, totalVideoFrames, droppedVideoFrames, visibility: document.visibilityState };
        });
        console.log('SONDA', name, JSON.stringify(result));
        for (const line of new Set(lines.map((entry) => entry.replace(/\d+:\d\d:\d\d\.\d+\s+\d+\s+\S+/, '').slice(0, 260)))) console.log('SONDA-LOG', name, line);
        await page.close();
    }
    await browser.close();
    server.close();
});
