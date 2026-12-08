
import { hola_editor } from './src/index'

// `?url` is how Vite emits the module as an asset and gives us its path; the
// package can also be handed bytes or a URL by whoever embeds it.
import wasmUrl from './src/hola_wasm.wasm?url'

const hello_code = `
Page {
    Hero {
        name: "strhe"
        p: true
        l: false
        i: 123
        Image {
            urls: [
            "http://xx", 'http://' //urls of image
            ]
        }
    }
}
`
hola_editor({
    code: hello_code,
    parent_id: "app",
    wasm: wasmUrl,
    changed_cb: (code) => {
        console.log('changed. sync to server.')
    }
}).catch((error) => console.error('the editor failed to start', error))