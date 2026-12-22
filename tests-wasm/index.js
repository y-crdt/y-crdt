import * as map from './y-map.tests.js'
import * as array from './y-array.tests.js'
import * as text from './y-text.tests.js'
import * as xml from './y-xml.tests.js'
import * as doc from './y-doc.tests.js'
import * as node from './y-node.tests.js'
import * as undo from './y-undo.tests.js'
import * as encoding from './encoding.tests.js'
import * as snapshot from './snapshot.tests.js'
import * as relativePositions from './relative-positions.tests.js'
import * as editingTraces from './editing-traces.tests.js'
import * as yjsInterop from './yjs-interop.tests.js'

import {runTests} from 'lib0/testing'
import {isBrowser, isNode} from 'lib0/environment'
import * as log from 'lib0/logging'
import {setPanicHook} from 'ywasm'

setPanicHook()
if (isBrowser) {
    log.createVConsole(document.body)
}
runTests({
    map, array, text, xml, doc, node, undo, encoding, snapshot, relativePositions, editingTraces, yjsInterop
}).then(success => {
    /* istanbul ignore next */
    if (isNode) {
        process.exit(success ? 0 : 1)
    }
})
