// Writes one deterministic trace for a case. Usage: node make-trace.cjs <case> <outFile>
const fs = require('node:fs');
const { buildTrace } = require('./trace.cjs');
const [caseName, out] = process.argv.slice(2);
fs.writeFileSync(out, JSON.stringify(buildTrace(caseName)));
