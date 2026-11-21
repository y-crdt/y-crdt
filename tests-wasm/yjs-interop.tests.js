/**
 * Interoperability tests between ywasm (Yrs compiled to WebAssembly) and the reference
 * JavaScript implementation - Yjs v14 (`@y/y`).
 *
 * Every test produces changes on one side (or on both sides concurrently), exchanges binary
 * updates between ywasm and Yjs documents using both lib0 v1 and v2 encodings and verifies
 * that both implementations converge to the same state.
 */
import './testHelper.js' // eslint-disable-line

import * as Y from 'ywasm'
import * as Yjs from '@y/y'
import * as t from 'lib0/testing'
import * as prng from 'lib0/prng'

const ENCODINGS = [
    {name: 'v1', v2: false},
    {name: 'v2', v2: true},
]

/**
 * @param {Y.Doc|Yjs.Doc} doc
 * @return {boolean}
 */
const isYjs = doc => doc instanceof Yjs.Doc

/**
 * @param {Y.Doc|Yjs.Doc} doc
 * @return {Uint8Array}
 */
const encodeStateVector = doc => isYjs(doc) ? Yjs.encodeStateVector(doc) : Y.encodeStateVector(doc)

/**
 * @param {Y.Doc|Yjs.Doc} doc
 * @param {Uint8Array|undefined} stateVector
 * @param {boolean} v2
 * @return {Uint8Array}
 */
const encodeStateAsUpdate = (doc, stateVector, v2) => {
    if (isYjs(doc)) {
        return v2 ? Yjs.encodeStateAsUpdateV2(doc, stateVector) : Yjs.encodeStateAsUpdate(doc, stateVector)
    } else {
        return v2 ? Y.encodeStateAsUpdateV2(doc, stateVector) : Y.encodeStateAsUpdate(doc, stateVector)
    }
}

/**
 * @param {Y.Doc|Yjs.Doc} doc
 * @param {Uint8Array} update
 * @param {boolean} v2
 */
const applyUpdate = (doc, update, v2) => {
    if (isYjs(doc)) {
        v2 ? Yjs.applyUpdateV2(doc, update, 'interop') : Yjs.applyUpdate(doc, update, 'interop')
    } else {
        v2 ? Y.applyUpdateV2(doc, update, 'interop') : Y.applyUpdate(doc, update, 'interop')
    }
}

/**
 * Exchanges missing updates between all pairs of documents, using a state vector of a receiver.
 *
 * @param {Array<Y.Doc|Yjs.Doc>} docs
 * @param {boolean} v2
 */
const sync = (docs, v2) => {
    for (const d1 of docs) {
        for (const d2 of docs) {
            if (d1 !== d2) {
                const sv = encodeStateVector(d1)
                const update = encodeStateAsUpdate(d2, sv, v2)
                applyUpdate(d1, update, v2)
            }
        }
    }
}

/**
 * Sends a full document state from `from` to `to`.
 *
 * @param {Y.Doc|Yjs.Doc} from
 * @param {Y.Doc|Yjs.Doc} to
 * @param {boolean} v2
 */
const send = (from, to, v2) => applyUpdate(to, encodeStateAsUpdate(from, undefined, v2), v2)

/**
 * @param {number} clientID
 * @return {Yjs.Doc}
 */
const newYjsDoc = clientID => {
    const doc = new Yjs.Doc()
    doc.clientID = clientID
    return doc
}

/**
 * @param {number} clientID
 * @return {Y.Doc}
 */
const newYwasmDoc = clientID => new Y.Doc({clientID})

/**
 * Content of a node (nested nodes included) as a plain delta object, comparable between
 * implementations: Yjs returns lib0 delta instances, while ywasm returns plain objects.
 *
 * @param {Y.Node|Yjs.Node} node
 * @return {any}
 */
const deltaOf = node => {
    const d = node.toDeltaDeep()
    const {type, ...content} = typeof d.toJSON === 'function' ? d.toJSON() : d
    return content
}

/**
 * Runs a given test body once for every supported update encoding.
 *
 * @param {function(boolean, string):void} f
 */
const forEachEncoding = f => {
    for (const {name, v2} of ENCODINGS) {
        f(v2, name)
    }
}

// --------------------------------------------------------------------------------------------
// Text
// --------------------------------------------------------------------------------------------

/**
 * @param {t.TestCase} tc
 */
export const testTextYjsToYwasm = tc => {
    forEachEncoding((v2, enc) => {
        const yjs = newYjsDoc(1)
        const ytext = yjs.get('text')
        ytext.insert(0, 'hello world!')
        ytext.delete(5, 6)
        ytext.insert(5, ' Yrs')

        const ywasm = newYwasmDoc(2)
        const wtext = ywasm.get('text')
        send(yjs, ywasm, v2)

        t.compareStrings(wtext.toString(), 'hello Yrs!', enc)
        t.compare(wtext.length, ytext.length, enc)
    })
}

/**
 * @param {t.TestCase} tc
 */
export const testTextYwasmToYjs = tc => {
    forEachEncoding((v2, enc) => {
        const ywasm = newYwasmDoc(1)
        const wtext = ywasm.get('text')
        wtext.insert(0, 'hello world!')
        wtext.delete(5, 6)
        wtext.insert(5, ' Yjs')

        const yjs = newYjsDoc(2)
        const ytext = yjs.get('text')
        send(ywasm, yjs, v2)

        t.compareStrings(ytext.toString(), 'hello Yjs!', enc)
        t.compare(ytext.length, wtext.length, enc)
    })
}

/**
 * Text using characters outside of Basic Multilingual Plane (surrogate pairs in UTF-16)
 * and multi-byte UTF-8 characters. Offsets on both sides are expected to be counted in UTF-16
 * code units.
 *
 * @param {t.TestCase} tc
 */
export const testTextUnicode = tc => {
    forEachEncoding((v2, enc) => {
        const yjs = newYjsDoc(1)
        const ywasm = newYwasmDoc(2)
        const ytext = yjs.get('text')
        const wtext = ywasm.get('text')

        ytext.insert(0, 'こんにちは😀世界')
        sync([yjs, ywasm], v2)
        t.compareStrings(wtext.toString(), ytext.toString(), enc)
        t.compare(wtext.length, ytext.length, enc)

        // insert right after the emoji (which takes 2 UTF-16 code units)
        wtext.insert(7, '🎉')
        wtext.delete(0, 1)
        sync([yjs, ywasm], v2)
        t.compareStrings(ytext.toString(), 'んにちは😀🎉世界', enc)

        ytext.delete(4, 4) // remove both emojis
        ytext.insert(4, 'ü')
        sync([yjs, ywasm], v2)
        t.compareStrings(wtext.toString(), 'んにちはü世界', enc)
        t.compare(wtext.length, ytext.length, enc)
    })
}

/**
 * @param {t.TestCase} tc
 */
export const testTextFormatting = tc => {
    forEachEncoding((v2, enc) => {
        // Yjs -> ywasm
        {
            const yjs = newYjsDoc(1)
            const ytext = yjs.get('text')
            ytext.insert(0, 'abc', {bold: true})
            ytext.insert(3, 'def')
            ytext.insert(6, 'ghi', {italic: true, color: '#ff0000'})
            ytext.format(1, 4, {underline: true})
            ytext.format(7, 1, {italic: null})

            const ywasm = newYwasmDoc(2)
            send(yjs, ywasm, v2)
            t.compare(deltaOf(ywasm.get('text')), deltaOf(ytext), enc)
        }
        // ywasm -> Yjs
        {
            const ywasm = newYwasmDoc(1)
            const wtext = ywasm.get('text')
            wtext.insert(0, 'abc', {bold: true})
            wtext.insert(3, 'def')
            wtext.insert(6, 'ghi', {italic: true, color: '#ff0000'})
            wtext.format(1, 4, {underline: true})
            wtext.format(7, 1, {italic: null})

            const yjs = newYjsDoc(2)
            send(ywasm, yjs, v2)
            t.compare(deltaOf(yjs.get('text')), deltaOf(wtext), enc)
        }
    })
}

/**
 * @param {t.TestCase} tc
 */
export const testTextEmbeds = tc => {
    forEachEncoding((v2, enc) => {
        const yjs = newYjsDoc(1)
        const ywasm = newYwasmDoc(2)
        const ytext = yjs.get('text')
        const wtext = ywasm.get('text')

        ytext.insert(0, 'ab')
        ytext.insert(1, [{image: 'https://example.com/a.png'}], {width: 100})
        sync([yjs, ywasm], v2)
        t.compare(deltaOf(wtext), deltaOf(ytext), enc)

        wtext.insert(3, [{formula: 'e=mc^2'}])
        sync([yjs, ywasm], v2)
        t.compare(deltaOf(ytext), {
            children: [
                {type: 'insert', insert: 'a'},
                {type: 'insert', insert: [{image: 'https://example.com/a.png'}], format: {width: 100}},
                {type: 'insert', insert: 'b'},
                {type: 'insert', insert: [{formula: 'e=mc^2'}]},
            ],
        }, enc)
        t.compare(deltaOf(wtext), deltaOf(ytext), enc)
    })
}

/**
 * @param {t.TestCase} tc
 */
export const testTextApplyDelta = tc => {
    forEachEncoding((v2, enc) => {
        const yjs = newYjsDoc(1)
        const ywasm = newYwasmDoc(2)
        const ytext = yjs.get('text')
        const wtext = ywasm.get('text')

        // Yjs accepts only lib0 delta instances: take one from another document
        const source = newYjsDoc(3).get('text')
        source.insert(0, 'Hello')
        source.insert(5, ' world', {bold: true})
        ytext.applyDelta(source.toDelta())
        sync([yjs, ywasm], v2)
        wtext.applyDelta({
            children: [
                {type: 'retain', retain: 6},
                {type: 'retain', retain: 5, format: {bold: null, italic: true}},
                {type: 'insert', insert: '!'},
            ],
        })
        sync([yjs, ywasm], v2)

        const expected = {
            children: [
                {type: 'insert', insert: 'Hello'},
                {type: 'insert', insert: ' ', format: {bold: true}},
                {type: 'insert', insert: 'world', format: {italic: true}},
                {type: 'insert', insert: '!'},
            ],
        }
        t.compare(deltaOf(ytext), expected, enc)
        t.compare(deltaOf(wtext), expected, enc)
    })
}

// --------------------------------------------------------------------------------------------
// Attributes (maps)
// --------------------------------------------------------------------------------------------

const PRIMITIVES = {
    string: 'value',
    emptyString: '',
    integer: 42,
    negative: -7,
    bigInteger: 2 ** 40,
    float: 3.1415,
    boolTrue: true,
    boolFalse: false,
    nil: null,
    array: [1, 'two', false, null, [3]],
    object: {nested: {deep: 'value'}, list: [1, 2, 3]},
}

/**
 * @param {t.TestCase} tc
 */
export const testMapPrimitivesYjsToYwasm = tc => {
    forEachEncoding((v2, enc) => {
        const yjs = newYjsDoc(1)
        const ymap = yjs.get('map')
        for (const [key, value] of Object.entries(PRIMITIVES)) {
            ymap.setAttr(key, value)
        }
        ymap.setAttr('binary', new Uint8Array([1, 2, 3, 255]))
        ymap.setAttr('removed', 'x')
        ymap.deleteAttr('removed')

        const ywasm = newYwasmDoc(2)
        send(yjs, ywasm, v2)
        const wmap = ywasm.get('map')

        t.compare(wmap.attrSize, ymap.attrSize, enc)
        for (const [key, value] of Object.entries(PRIMITIVES)) {
            t.compare(wmap.getAttr(key), value, `${enc}: ${key}`)
        }
        t.compare(wmap.getAttr('binary'), new Uint8Array([1, 2, 3, 255]), enc)
        t.compare(wmap.getAttr('removed'), undefined, enc)
    })
}

/**
 * @param {t.TestCase} tc
 */
export const testMapPrimitivesYwasmToYjs = tc => {
    forEachEncoding((v2, enc) => {
        const ywasm = newYwasmDoc(1)
        const wmap = ywasm.get('map')
        for (const [key, value] of Object.entries(PRIMITIVES)) {
            wmap.setAttr(key, value)
        }
        wmap.setAttr('binary', new Uint8Array([1, 2, 3, 255]))
        wmap.setAttr('removed', 'x')
        wmap.deleteAttr('removed')

        const yjs = newYjsDoc(2)
        send(ywasm, yjs, v2)
        const ymap = yjs.get('map')

        t.compare(ymap.attrSize, wmap.attrSize, enc)
        for (const [key, value] of Object.entries(PRIMITIVES)) {
            t.compare(ymap.getAttr(key), value, `${enc}: ${key}`)
        }
        t.compare(ymap.getAttr('binary'), new Uint8Array([1, 2, 3, 255]), enc)
        t.compare(ymap.hasAttr('removed'), false, enc)
    })
}

/**
 * @param {t.TestCase} tc
 */
export const testMapNestedTypes = tc => {
    forEachEncoding((v2, enc) => {
        for (const [A, B] of [[Yjs, Y], [Y, Yjs]]) {
            const from = A === Yjs ? newYjsDoc(1) : newYwasmDoc(1)
            const map = from.get('map')
            const inner = new A.Node()
            map.setAttr('map', inner)
            inner.setAttr('key', 'value')
            // content added before the node is integrated
            const array = new A.Node()
            array.insert(0, [1, 2, 3])
            map.setAttr('array', array)
            array.push([4])
            const text = new A.Node()
            map.setAttr('text', text)
            text.insert(0, 'hello')

            const to = B === Yjs ? newYjsDoc(2) : newYwasmDoc(2)
            send(from, to, v2)
            const received = to.get('map')
            t.assert(received.getAttr('map') instanceof B.Node, enc)
            t.compare(received.toJSON(), {
                attrs: {
                    map: {attrs: {key: 'value'}},
                    array: {children: [1, 2, 3, 4]},
                    text: {children: ['hello']},
                },
            }, enc)
            t.compare(received.toJSON(), map.toJSON(), enc)
        }
    })
}

/**
 * Concurrent writes to the same key must be resolved in the same way by both implementations.
 *
 * @param {t.TestCase} tc
 */
export const testMapConcurrentConflict = tc => {
    forEachEncoding((v2, enc) => {
        for (const [yjsID, ywasmID] of [[1, 2], [2, 1]]) {
            const yjs = newYjsDoc(yjsID)
            const ywasm = newYwasmDoc(ywasmID)
            yjs.get('map').setAttr('key', 'yjs')
            yjs.get('map').setAttr('yjs-only', 1)
            ywasm.get('map').setAttr('key', 'ywasm')
            ywasm.get('map').setAttr('ywasm-only', 2)

            sync([yjs, ywasm], v2)

            const yjsJson = yjs.get('map').toJSON()
            const ywasmJson = ywasm.get('map').toJSON()
            t.compare(ywasmJson, yjsJson, enc)
            t.compare(Object.keys(yjsJson.attrs).length, 3, enc)
        }
    })
}

// --------------------------------------------------------------------------------------------
// Children (arrays)
// --------------------------------------------------------------------------------------------

/**
 * @param {t.TestCase} tc
 */
export const testArray = tc => {
    forEachEncoding((v2, enc) => {
        const yjs = newYjsDoc(1)
        const ywasm = newYwasmDoc(2)
        const yarr = yjs.get('array')
        const warr = ywasm.get('array')

        yarr.insert(0, [1, 'two', {three: 3}, [4], null, true])
        sync([yjs, ywasm], v2)
        t.compare(warr.toJSON(), yarr.toJSON(), enc)

        warr.delete(1, 2)
        warr.insert(1, ['inserted by ywasm'])
        warr.push([7, 8, 9])
        sync([yjs, ywasm], v2)
        t.compare(yarr.toJSON(), {children: [1, 'inserted by ywasm', [4], null, true, 7, 8, 9]}, enc)

        yarr.delete(0, 1)
        yarr.push([new Uint8Array([10, 20])])
        sync([yjs, ywasm], v2)
        t.compare(warr.length, yarr.length, enc)
        t.compare(warr.toJSON(), yarr.toJSON(), enc)
        t.compare(warr.get(warr.length - 1), new Uint8Array([10, 20]), enc)
    })
}

/**
 * @param {t.TestCase} tc
 */
export const testArrayNestedTypes = tc => {
    forEachEncoding((v2, enc) => {
        const yjs = newYjsDoc(1)
        const ywasm = newYwasmDoc(2)
        const yarr = yjs.get('array')
        const warr = ywasm.get('array')

        const ymap = new Yjs.Node()
        yarr.insert(0, [ymap])
        ymap.setAttr('a', 1)
        sync([yjs, ywasm], v2)

        warr.get(0).setAttr('b', 2)
        warr.push([Y.Node.from({children: [{type: 'insert', insert: ['x', 'y']}]})])
        sync([yjs, ywasm], v2)

        t.compare(yarr.toJSON(), {children: [{attrs: {a: 1, b: 2}}, {children: ['x', 'y']}]}, enc)
        yarr.get(1).insert(1, ['z'])
        sync([yjs, ywasm], v2)
        t.compare(warr.toJSON(), {children: [{attrs: {a: 1, b: 2}}, {children: ['x', 'z', 'y']}]}, enc)
    })
}

// --------------------------------------------------------------------------------------------
// Named nodes (XML elements)
// --------------------------------------------------------------------------------------------

/**
 * @param {Y|Yjs} lib
 * @param {Y.Doc|Yjs.Doc} doc
 */
const fillXml = (lib, doc) => {
    const xml = doc.get('xml')
    const p = new lib.Node('p')
    xml.insert(0, [p])
    p.setAttr('class', 'paragraph')
    p.insert(0, 'hello ')
    p.insert(6, 'world', {bold: true})
    const div = new lib.Node('div')
    xml.insert(1, [div])
    div.insert(0, [new lib.Node('br')])
}

/**
 * @param {Y.Doc|Yjs.Doc} received
 * @param {Y.Doc|Yjs.Doc} sent
 * @param {string} enc
 */
const assertXml = (received, sent, enc) => {
    const xml = received.get('xml')
    t.compare(xml.length, 2, enc)
    const p = xml.get(0)
    t.compareStrings(p.name, 'p', enc)
    t.compare(p.getAttr('class'), 'paragraph', enc)
    t.compareStrings(xml.toString(), '<p class="paragraph">hello world</p><div><br /></div>', enc)
    t.compareStrings(xml.toString(), sent.get('xml').toString(), enc)
    t.compare(deltaOf(xml), deltaOf(sent.get('xml')), enc)
}

/**
 * @param {t.TestCase} tc
 */
export const testXmlYjsToYwasm = tc => {
    forEachEncoding((v2, enc) => {
        const yjs = newYjsDoc(1)
        fillXml(Yjs, yjs)
        const ywasm = newYwasmDoc(2)
        send(yjs, ywasm, v2)
        assertXml(ywasm, yjs, enc)
    })
}

/**
 * @param {t.TestCase} tc
 */
export const testXmlYwasmToYjs = tc => {
    forEachEncoding((v2, enc) => {
        const ywasm = newYwasmDoc(1)
        fillXml(Y, ywasm)
        const yjs = newYjsDoc(2)
        send(ywasm, yjs, v2)
        assertXml(yjs, ywasm, enc)
    })
}

// --------------------------------------------------------------------------------------------
// Document-level features
// --------------------------------------------------------------------------------------------

/**
 * Incremental updates emitted by one implementation via 'update' events
 * must be applicable by the other one.
 *
 * @param {t.TestCase} tc
 */
export const testIncrementalUpdates = tc => {
    const yjs = newYjsDoc(1)
    const ywasm = newYwasmDoc(2)
    yjs.on('update', (update, origin) => {
        if (origin !== 'interop') {
            Y.applyUpdate(ywasm, update, 'interop')
        }
    })
    ywasm.on('update', (update, origin) => {
        if (origin !== 'interop') {
            Yjs.applyUpdate(yjs, update, 'interop')
        }
    })

    const ytext = yjs.get('text')
    const wtext = ywasm.get('text')
    ytext.insert(0, 'abc')
    wtext.insert(3, 'def')
    ytext.delete(1, 1)
    wtext.format(0, 2, {bold: true})
    ywasm.get('map').setAttr('k', 'v')
    yjs.get('array').insert(0, [1, 2])

    t.compareStrings(ytext.toString(), 'acdef')
    t.compare(deltaOf(wtext), deltaOf(ytext))
    t.compare(yjs.get('map').toJSON(), {attrs: {k: 'v'}})
    t.compare(ywasm.get('array').toJSON(), {children: [1, 2]})
}

/**
 * State vectors and partial (diff) updates produced by one implementation
 * must be understood by the other one.
 *
 * @param {t.TestCase} tc
 */
export const testStateVectorDiff = tc => {
    forEachEncoding((v2, enc) => {
        const yjs = newYjsDoc(1)
        const ywasm = newYwasmDoc(2)
        yjs.get('text').insert(0, 'abc')
        sync([yjs, ywasm], v2)

        // ywasm produces more changes, Yjs requests only the missing ones
        ywasm.get('text').insert(3, 'def')
        const sv = Yjs.encodeStateVector(yjs)
        const diff = encodeStateAsUpdate(ywasm, sv, v2)
        const full = encodeStateAsUpdate(ywasm, undefined, v2)
        t.assert(diff.length < full.length, enc)
        applyUpdate(yjs, diff, v2)
        t.compareStrings(yjs.get('text').toString(), 'abcdef', enc)

        // state vectors should be equal
        t.compare(
            Yjs.decodeStateVector(Y.encodeStateVector(ywasm)),
            Yjs.decodeStateVector(Yjs.encodeStateVector(yjs)),
            enc
        )
    })
}

/**
 * Updates applied out-of-order (with missing dependencies) must be stashed as pending
 * and integrated once missing updates arrive.
 *
 * @param {t.TestCase} tc
 */
export const testOutOfOrderUpdates = tc => {
    forEachEncoding((v2, enc) => {
        const yjs = newYjsDoc(1)
        const updates = []
        yjs.on(v2 ? 'updateV2' : 'update', update => updates.push(update))
        const ytext = yjs.get('text')
        ytext.insert(0, 'a')
        ytext.insert(1, 'b')
        ytext.insert(2, 'c')
        ytext.delete(0, 1)

        const ywasm = newYwasmDoc(2)
        for (const update of updates.slice().reverse()) {
            applyUpdate(ywasm, update, v2)
        }
        t.compareStrings(ywasm.get('text').toString(), 'bc', enc)
    })
}

/**
 * Updates produced by ywasm must be processable by Yjs update utilities
 * (merge, diff, format conversion) and vice versa.
 *
 * @param {t.TestCase} tc
 */
export const testUpdateUtilities = tc => {
    const ywasm = newYwasmDoc(1)
    const wtext = ywasm.get('text')
    const updates = []
    ywasm.on('update', update => updates.push(update))
    wtext.insert(0, 'hello')
    wtext.insert(5, ' world')
    wtext.delete(0, 1)

    // merge updates produced by ywasm using Yjs
    const merged = Yjs.mergeUpdates(updates)
    const yjs = newYjsDoc(2)
    Yjs.applyUpdate(yjs, merged)
    t.compareStrings(yjs.get('text').toString(), 'ello world')

    // convert ywasm v1 update into v2 using Yjs and apply it back to ywasm
    const v2 = Yjs.convertUpdateFormatV1ToV2(Y.encodeStateAsUpdate(ywasm))
    const ywasm2 = newYwasmDoc(3)
    Y.applyUpdateV2(ywasm2, v2)
    t.compareStrings(ywasm2.get('text').toString(), 'ello world')

    // convert ywasm v2 update into v1 using Yjs
    const v1 = Yjs.convertUpdateFormatV2ToV1(Y.encodeStateAsUpdateV2(ywasm))
    const yjs2 = newYjsDoc(4)
    Yjs.applyUpdate(yjs2, v1)
    t.compareStrings(yjs2.get('text').toString(), 'ello world')

    // Yjs diffUpdate on ywasm update
    yjs.get('text').insert(0, 'H')
    const diff = Yjs.diffUpdate(Yjs.encodeStateAsUpdate(yjs), Y.encodeStateVector(ywasm))
    Y.applyUpdate(ywasm, diff)
    t.compareStrings(wtext.toString(), 'Hello world')
}

/**
 * Garbage collected (deleted) content must be correctly encoded and decoded by both sides.
 *
 * @param {t.TestCase} tc
 */
export const testDeletedContent = tc => {
    forEachEncoding((v2, enc) => {
        const yjs = newYjsDoc(1)
        const yarr = yjs.get('array')
        const inner = new Yjs.Node()
        yarr.insert(0, ['a', inner, 'b'])
        const nested = new Yjs.Node()
        inner.setAttr('x', nested)
        nested.insert(0, 'nested')
        yarr.delete(1, 1)
        yjs.get('text').insert(0, 'to be removed')
        yjs.get('text').delete(0, 6)

        const ywasm = newYwasmDoc(2)
        send(yjs, ywasm, v2)
        t.compare(ywasm.get('array').toJSON(), {children: ['a', 'b']}, enc)
        t.compareStrings(ywasm.get('text').toString(), 'removed', enc)

        // round trip back to a fresh Yjs document
        const yjs2 = newYjsDoc(3)
        send(ywasm, yjs2, v2)
        t.compare(yjs2.get('array').toJSON(), {children: ['a', 'b']}, enc)
        t.compareStrings(yjs2.get('text').toString(), 'removed', enc)
        t.compare(
            Yjs.decodeStateVector(Yjs.encodeStateVector(yjs2)),
            Yjs.decodeStateVector(Yjs.encodeStateVector(yjs)),
            enc
        )
    })
}

/**
 * @param {t.TestCase} tc
 */
export const testSubdocuments = tc => {
    forEachEncoding((v2, enc) => {
        const yjs = newYjsDoc(1)
        const subdoc = new Yjs.Doc({guid: 'subdoc-guid'})
        yjs.get('map').setAttr('subdoc', subdoc)

        const ywasm = newYwasmDoc(2)
        send(yjs, ywasm, v2)
        const wsubdoc = ywasm.get('map').getAttr('subdoc')
        t.assert(wsubdoc instanceof Y.Doc, enc)
        t.compareStrings(wsubdoc.guid, 'subdoc-guid', enc)

        ywasm.get('map').setAttr('subdoc2', new Y.Doc({guid: 'another-guid'}))
        const yjs2 = newYjsDoc(3)
        send(ywasm, yjs2, v2)
        const ysubdoc2 = yjs2.get('map').getAttr('subdoc2')
        t.assert(ysubdoc2 instanceof Yjs.Doc, enc)
        t.compareStrings(ysubdoc2.guid, 'another-guid', enc)
        t.compareStrings(yjs2.get('map').getAttr('subdoc').guid, 'subdoc-guid', enc)
    })
}

/**
 * @return {{yjs: Yjs.Doc, ywasm: Y.Doc}}
 */
const snapshotFixture = () => {
    const yjs = new Yjs.Doc({gc: false})
    yjs.clientID = 1
    yjs.get('text').insert(0, 'hello')
    yjs.get('text').delete(0, 1)
    yjs.get('text').delete(2, 1)

    const ywasm = new Y.Doc({clientID: 2, gc: false})
    send(yjs, ywasm, false)
    return {yjs, ywasm}
}

/**
 * Snapshots encoded by one side must be decodable by the other.
 *
 * @param {t.TestCase} tc
 */
export const testSnapshotsV1 = tc => {
    const {yjs, ywasm} = snapshotFixture()
    const ysnap = Yjs.snapshot(yjs)
    const wsnap = Y.snapshot(ywasm)

    t.compare(Y.encodeSnapshot(wsnap), Yjs.encodeSnapshot(ysnap))
    t.assert(Y.equalSnapshots(Y.decodeSnapshot(Yjs.encodeSnapshot(ysnap)), wsnap))
    t.assert(Yjs.equalSnapshots(Yjs.decodeSnapshot(Y.encodeSnapshot(wsnap)), ysnap))
}

/**
 * @param {t.TestCase} tc
 */
export const testSnapshotsV2 = tc => {
    const {yjs, ywasm} = snapshotFixture()
    const ysnap = Yjs.snapshot(yjs)
    const wsnap = Y.snapshot(ywasm)

    t.compare(Y.encodeSnapshotV2(wsnap), Yjs.encodeSnapshotV2(ysnap))
    t.assert(Y.equalSnapshots(Y.decodeSnapshotV2(Yjs.encodeSnapshotV2(ysnap)), wsnap))
    t.assert(Yjs.equalSnapshots(Yjs.decodeSnapshotV2(Y.encodeSnapshotV2(wsnap)), ysnap))
}

// --------------------------------------------------------------------------------------------
// Concurrent editing / convergence
// --------------------------------------------------------------------------------------------

/**
 * @param {Yjs.Doc} yjs
 * @param {Y.Doc} ywasm
 * @param {string} enc
 */
const assertConverged = (yjs, ywasm, enc) => {
    t.compareStrings(ywasm.get('text').toString(), yjs.get('text').toString(), enc)
    t.compare(deltaOf(ywasm.get('text')), deltaOf(yjs.get('text')), enc)
    t.compare(ywasm.get('array').toJSON(), yjs.get('array').toJSON(), enc)
    t.compare(ywasm.get('map').toJSON(), yjs.get('map').toJSON(), enc)
    t.compare(
        Yjs.decodeStateVector(Y.encodeStateVector(ywasm)),
        Yjs.decodeStateVector(Yjs.encodeStateVector(yjs)),
        enc
    )
}

/**
 * @param {t.TestCase} tc
 */
export const testConcurrentText = tc => {
    forEachEncoding((v2, enc) => {
        for (const [yjsID, ywasmID] of [[1, 2], [2, 1]]) {
            const yjs = newYjsDoc(yjsID)
            const ywasm = newYwasmDoc(ywasmID)
            yjs.get('text').insert(0, 'abcdef')
            sync([yjs, ywasm], v2)

            // concurrent inserts at the same position and overlapping deletes
            yjs.get('text').insert(3, 'XXX')
            yjs.get('text').delete(0, 2)
            ywasm.get('text').insert(3, 'YYY')
            ywasm.get('text').delete(1, 3)
            ywasm.get('text').format(0, 2, {bold: true})
            sync([yjs, ywasm], v2)

            assertConverged(yjs, ywasm, enc)
        }
    })
}

/**
 * Two Yjs documents and two ywasm documents editing concurrently.
 *
 * @param {t.TestCase} tc
 */
export const testConcurrentManyPeers = tc => {
    forEachEncoding((v2, enc) => {
        const docs = [newYjsDoc(1), newYwasmDoc(2), newYjsDoc(3), newYwasmDoc(4)]
        docs.forEach((doc, i) => {
            doc.get('text').insert(0, `${isYjs(doc) ? 'yjs' : 'ywasm'}${i}`)
            doc.get('array').insert(0, [i])
            doc.get('map').setAttr('key', i)
        })
        sync(docs, v2)
        const [yjs1, ywasm2, yjs3, ywasm4] = docs
        assertConverged(yjs1, ywasm2, enc)
        assertConverged(yjs3, ywasm4, enc)
        assertConverged(yjs1, ywasm4, enc)
    })
}

/**
 * @param {prng.PRNG} gen
 * @param {Y.Doc|Yjs.Doc} doc
 */
const randomOp = (gen, doc) => {
    const text = doc.get('text')
    const array = doc.get('array')
    const map = doc.get('map')
    switch (prng.int32(gen, 0, 6)) {
        case 0: {
            const pos = prng.int32(gen, 0, text.length)
            text.insert(pos, prng.word(gen, 1, 5))
            break
        }
        case 1: {
            if (text.length > 0) {
                const pos = prng.int32(gen, 0, text.length - 1)
                const len = prng.int32(gen, 1, Math.min(3, text.length - pos))
                text.delete(pos, len)
            }
            break
        }
        case 2: {
            if (text.length > 0) {
                const pos = prng.int32(gen, 0, text.length - 1)
                const len = prng.int32(gen, 1, text.length - pos)
                text.format(pos, len, {bold: prng.bool(gen) ? true : null})
            }
            break
        }
        case 3: {
            const pos = prng.int32(gen, 0, array.length)
            array.insert(pos, [prng.int32(gen, 0, 1000)])
            break
        }
        case 4: {
            if (array.length > 0) {
                array.delete(prng.int32(gen, 0, array.length - 1), 1)
            }
            break
        }
        case 5: {
            map.setAttr(prng.oneOf(gen, ['a', 'b', 'c']), prng.word(gen, 1, 3))
            break
        }
        default: {
            map.deleteAttr(prng.oneOf(gen, ['a', 'b', 'c']))
        }
    }
}

/**
 * Randomized concurrent editing between Yjs and ywasm peers. After every round all peers
 * exchange updates and must converge to an identical state.
 *
 * @param {t.TestCase} tc
 */
export const testRandomizedConvergence = tc => {
    forEachEncoding((v2, enc) => {
        const gen = tc.prng
        const yjsDocs = [newYjsDoc(1), newYjsDoc(3)]
        const ywasmDocs = [newYwasmDoc(2), newYwasmDoc(4)]
        for (let round = 0; round < 30; round++) {
            for (const doc of yjsDocs) {
                const ops = prng.int32(gen, 1, 5)
                for (let i = 0; i < ops; i++) randomOp(gen, doc)
            }
            for (const doc of ywasmDocs) {
                const ops = prng.int32(gen, 1, 5)
                for (let i = 0; i < ops; i++) randomOp(gen, doc)
            }
            // occasionally sync only part of the peers, to produce more complex concurrent histories
            if (prng.bool(gen)) {
                sync([yjsDocs[0], ywasmDocs[0]], v2)
            } else {
                sync([...yjsDocs, ...ywasmDocs], v2)
                for (const yjs of yjsDocs) {
                    for (const ywasm of ywasmDocs) {
                        assertConverged(yjs, ywasm, `${enc} round ${round}`)
                    }
                }
            }
        }
        sync([...yjsDocs, ...ywasmDocs], v2)
        for (const yjs of yjsDocs) {
            for (const ywasm of ywasmDocs) {
                assertConverged(yjs, ywasm, enc)
            }
        }
    })
}
