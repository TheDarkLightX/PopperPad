"use strict";

// Measurement adapter for the unprocessed wasm-bindgen 0.2.127 ABI. The
// compiled export returns String/JsError via four wasm32 return words.
const fs = require("node:fs");
const { performance } = require("node:perf_hooks");

function reader(modulePath) {
    const module = new WebAssembly.Module(fs.readFileSync(modulePath));
    const imports = {};
    for (const descriptor of WebAssembly.Module.imports(module)) {
        if (descriptor.kind !== "function") {
            throw new Error(`Unexpected wasm import ${descriptor.name}`);
        }
        imports[descriptor.module] ??= {};
        imports[descriptor.module][descriptor.name] = () => {
            throw new Error(`Wasm import invoked ${descriptor.name}`);
        };
    }
    const wasm = new WebAssembly.Instance(module, imports).exports;
    const decoder = new TextDecoder("utf-8", { fatal: true });
    if (wasm.check_bundle.length !== 3) {
        throw new Error("Expected the pinned wasm-bindgen indirect result ABI");
    }
    return (request) => {
        const input = wasm.__wbindgen_malloc(request.byteLength, 1);
        const words = 4;
        const wordSize = Uint32Array.BYTES_PER_ELEMENT;
        const returned = wasm.__wbindgen_malloc(words * wordSize, wordSize);
        let result;
        let length;
        try {
            new Uint8Array(wasm.memory.buffer).set(request, input);
            // The borrow trampoline takes ownership of the input allocation.
            wasm.check_bundle(returned, input, request.byteLength);
            const resultWords = new Uint32Array(wasm.memory.buffer, returned, words);
            if (resultWords[3] !== 0) {
                throw new Error("The Rust checker rejected the request");
            }
            [result, length] = resultWords;
            return decoder.decode(new Uint8Array(wasm.memory.buffer, result, length));
        } finally {
            if (result !== undefined) {
                wasm.__wbindgen_free(result, length, 1);
            }
            wasm.__wbindgen_free(returned, words * wordSize, wordSize);
        }
    };
}

if (require.main === module) {
    const [wasm, requestFile, repeatText] = process.argv.slice(2);
    const request = fs.readFileSync(requestFile);
    const check = reader(wasm);
    const report = check(request);
    if (repeatText !== undefined) {
        const repeats = Number(repeatText);
        if (!Number.isSafeInteger(repeats) || repeats < 1) {
            throw new Error("Expected a positive repeat count");
        }
        const before = performance.now();
        for (let run = 0; run < repeats; run++) {
            check(request);
        }
        process.stdout.write(JSON.stringify({
            report: JSON.parse(report), repeats, wall_ns: (performance.now() - before) * 1e6,
        }));
    } else {
        process.stdout.write(report);
    }
}

module.exports = { reader };
