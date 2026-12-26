import { execFileSync, spawn, type ChildProcess, type StdioOptions } from 'node:child_process';
import { once } from 'node:events';
import { existsSync } from 'node:fs';
import { join } from 'node:path';

export class Program {
    static ROOT = join(import.meta.dirname, '..');

    readonly process: ChildProcess;

    constructor(name: string, options: string[], stdio: StdioOptions, environment: NodeJS.ProcessEnv = {}) {
        this.process = spawn(Program.binary(name), options, { env: { ...process.env, ...environment }, stdio });
    }

    static binary(name: string): string {
        const target = process.env.CARGO_TARGET_DIR ?? join(Program.ROOT, 'target');
        const path = join(target, 'debug', process.platform === 'win32' ? `${name}.exe` : name);
        if (!existsSync(path)) {
            execFileSync('cargo', ['build', '--locked', '-p', 'fetchrush-cli', '-p', 'fetchrush-faults'], {
                cwd: Program.ROOT,
                stdio: 'inherit',
                env: { CARGO_BUILD_JOBS: '2', ...process.env },
            });
        }
        return path;
    }

    static async waitFor<Value>(what: string, condition: () => Value | Promise<Value>, timeout = 30_000): Promise<NonNullable<Value>> {
        const deadline = Date.now() + timeout;
        while (Date.now() <= deadline) {
            const value = await condition();
            if (value) return value;
            await new Promise((resolve) => setTimeout(resolve, 20));
        }
        throw new Error(`passou do prazo: ${what}`);
    }

    hasExited(): boolean {
        return this.process.exitCode !== null || this.process.signalCode !== null;
    }

    async stop(): Promise<void> {
        if (this.hasExited()) return;
        const exited = once(this.process, 'exit');
        this.process.kill('SIGINT');
        const stubborn = setTimeout(() => this.process.kill('SIGKILL'), 5000);
        await exited;
        clearTimeout(stubborn);
    }
}
