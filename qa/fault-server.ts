import { LocalServer } from './local-server.ts';
import { Program } from './program.ts';

export class FaultServer {
    private constructor(
        private readonly program: Program,
        readonly url: string,
        readonly sha: string,
        readonly size: number,
    ) {}

    static start(name: string, mib: number, kibPerSecond: number): Promise<FaultServer> {
        return LocalServer.onFreePort((port) => FaultServer.publish(port, name, mib, kibPerSecond));
    }

    private static async publish(port: number, name: string, mib: number, kibPerSecond: number): Promise<FaultServer> {
        const options = ['--port', port, '--name', name, '--size', mib, '--rate', kibPerSecond].map(String);
        const program = new Program('fetchrush-faults', options, ['ignore', 'pipe', 'inherit']);
        let output = '';
        program.process.stdout?.on('data', (part) => (output += part));
        try {
            const sha = await Program.waitFor('o fetchrush-faults', () => {
                if (program.hasExited()) throw new Error('o fetchrush-faults saiu antes da hora');
                return output.match(/sha-256\s+([0-9a-f]{64})/)?.[1];
            });
            return new FaultServer(program, `http://127.0.0.1:${port}/${name}`, sha, mib * 1024 * 1024);
        } catch (error) {
            await program.stop();
            throw error;
        }
    }

    stop(): Promise<void> {
        return this.program.stop();
    }
}
