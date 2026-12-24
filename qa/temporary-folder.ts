import { mkdtempSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { join } from 'node:path';

export class TemporaryFolder {
    static create(): string {
        return mkdtempSync(join(process.platform === 'darwin' ? '/private/tmp' : tmpdir(), 'fetchrush-'));
    }
}
