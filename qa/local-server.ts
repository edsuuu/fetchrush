import { once } from 'node:events';
import { createServer, type RequestListener, type Server } from 'node:http';
import type { AddressInfo } from 'node:net';

export class LocalServer {
    static PORTS = [4751, 4752, 4753, 4754, 4755, 4756, 4757, 4758];

    readonly port: number;

    private constructor(private readonly server: Server) {
        this.port = (server.address() as AddressInfo).port;
    }

    static async start(handler: RequestListener): Promise<LocalServer> {
        const server = createServer(handler);
        const deadline = Date.now() + 120_000;
        while (Date.now() <= deadline) {
            for (const port of LocalServer.PORTS) {
                server.listen(port, '127.0.0.1');
                try {
                    await once(server, 'listening');
                    return new LocalServer(server);
                } catch (error) {
                    if ((error as NodeJS.ErrnoException).code !== 'EADDRINUSE') throw error;
                }
            }
            await new Promise((resolve) => setTimeout(resolve, 200));
        }
        throw new Error(`nenhuma porta livre em ${LocalServer.PORTS.join(', ')}`);
    }

    static async freePort(): Promise<number> {
        const occupied = await LocalServer.start(() => {});
        occupied.close();
        return occupied.port;
    }

    /** Entre achar a porta livre e o programa abri-la, outro teste pode pegá-la: aí tenta de novo. */
    static async onFreePort<Started>(start: (port: number) => Promise<Started>): Promise<Started> {
        for (let attempts = 5; ; attempts--) {
            const port = await LocalServer.freePort();
            try {
                return await start(port);
            } catch (error) {
                if (attempts === 1) throw error;
            }
        }
    }

    url(path: string): string {
        return `http://127.0.0.1:${this.port}${path}`;
    }

    close(): void {
        this.server.closeAllConnections();
        this.server.close();
    }
}
