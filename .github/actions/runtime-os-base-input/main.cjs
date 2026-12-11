const {spawnSync} = require('node:child_process');
const path = require('node:path');
const script = path.resolve(__dirname, '../../../scripts/runtime-os-base-input.py');
const result = spawnSync('python3', ['-B', '-S', script], {stdio: 'inherit', env: process.env});
if (result.error) process.exit(1);
process.exit(result.status === null ? 1 : result.status);
