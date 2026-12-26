import { existsSync, mkdirSync, readFileSync, writeFileSync } from 'node:fs';
import { join } from 'node:path';
import { LocalServer } from './local-server.ts';
import { Program } from './program.ts';

export type Download = {
    url: string;
    expected_size: number | null;
    status: { type: string; path: string; reason: string };
};

export class FetchrushServer {
    private constructor(
        private readonly program: Program,
        readonly port: number,
        readonly token: string,
        readonly folder: string,
    ) {}

    static async start(root: string): Promise<FetchrushServer> {
        const data = join(root, 'data');
        const folder = join(root, 'downloads');
        mkdirSync(data);
        mkdirSync(folder);
        writeFileSync(join(data, 'state.json'), JSON.stringify({
            version: 1,
            next_id: 1,
            downloads: [],
            queues: [{ name: 'Principal', simultaneous: 3, enabled: true, schedule: null }],
            categories: [],
            settings: { default_folder: folder },
        }));
        return LocalServer.onFreePort((port) => FetchrushServer.serve(data, folder, port));
    }

    private static async serve(data: string, folder: string, port: number): Promise<FetchrushServer> {
        const program = new Program('fetchrush', ['serve', '--port', String(port)], ['ignore', 'ignore', 'inherit'], { FETCHRUSH_DIR: data });
        try {
            await Program.waitFor('a API do fetchrush serve', () => {
                if (program.hasExited()) throw new Error('o fetchrush serve saiu antes da hora');
                return existsSync(join(data, 'api.port'));
            }, 10_000);
        } catch (error) {
            await program.stop();
            throw error;
        }
        return new FetchrushServer(program, port, readFileSync(join(data, 'api.token'), 'utf8'), folder);
    }

    async list(): Promise<Download[]> {
        const response = await fetch(`http://127.0.0.1:${this.port}/v1/downloads`, {
            headers: { Authorization: `Bearer ${this.token}` },
        });
        if (!response.ok) throw new Error(`a lista respondeu ${response.status}`);
        return response.json();
    }

    finished(url: string): Promise<Download> {
        return Program.waitFor(`o fim de ${url}`, async () => (await this.list()).find(
            (download) => download.url === url && ['completed', 'error'].includes(download.status.type),
        ));
    }

    stop(): Promise<void> {
        return this.program.stop();
    }
}
