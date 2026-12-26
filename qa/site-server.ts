import { existsSync, readFileSync } from 'node:fs';
import { extname, join, sep } from 'node:path';
import { LocalServer } from './local-server.ts';
import { Program } from './program.ts';

export class SiteServer {
    static FOLDER = join(Program.ROOT, 'site');

    private static TYPES: Record<string, string> = {
        '.html': 'text/html; charset=utf-8',
        '.css': 'text/css',
        '.js': 'text/javascript',
        '.json': 'application/json',
        '.svg': 'image/svg+xml',
        '.png': 'image/png',
        '.woff2': 'font/woff2',
        '.txt': 'text/plain; charset=utf-8',
        '.mp4': 'video/mp4',
    };

    static start(): Promise<LocalServer> {
        return LocalServer.start((request, response) => {
            const path = decodeURIComponent(new URL(request.url!, 'http://localhost').pathname);
            const file = join(SiteServer.FOLDER, path.endsWith('/') ? `${path}index.html` : path);
            if (!file.startsWith(SiteServer.FOLDER + sep) || !existsSync(file)) return response.writeHead(404).end();
            const content = readFileSync(file);
            const headers = { 'Content-Type': SiteServer.TYPES[extname(file)] ?? 'application/octet-stream', 'Accept-Ranges': 'bytes' };
            const range = /^bytes=(\d+)-(\d*)$/.exec(request.headers.range ?? '');
            if (!range) return response.writeHead(200, { ...headers, 'Content-Length': content.length }).end(content);
            const start = Number(range[1]);
            const end = Math.min(Number(range[2] || Infinity), content.length - 1);
            const part = content.subarray(start, end + 1);
            const contentRange = `bytes ${start}-${end}/${content.length}`;
            return response.writeHead(206, { ...headers, 'Content-Length': part.length, 'Content-Range': contentRange }).end(part);
        });
    }
}
