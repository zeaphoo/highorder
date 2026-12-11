import { renderToStaticMarkup } from 'react-dom/server'

import { describe, expect, it } from 'vitest'

import { el } from '@highorder/webclient-core'

import { RenderTree } from '../src/render/RenderTree.jsx'

/** One row per Hola UI object this client claims to draw. */
const cases = [
  ['Page', {}, 'ho-page'],
  ['Column', {}, 'ho-col'],
  ['Row', {}, 'ho-row'],
  ['Card', { title: 'Card' }, 'ho-panel'],
  ['Title', { title: 'Title' }, 'ho-title'],
  ['PlainText', { text: 'Plain' }, 'Plain'],
  ['Paragraph', { text: 'Paragraph' }, 'Paragraph'],
  ['StatusText', { label: 'Status', text: 'ok' }, 'ho-status'],
  ['Divider', {}, 'separator'],
  ['Separator', {}, 'separator'],
  ['Button', { text: 'Run' }, 'ho-btn'],
  ['Progressbar', { percent: 20 }, 'aria-valuenow="20"'],
  ['Tag', { text: 'Tag' }, 'ho-badge'],
  ['Input', { name: 'q', label: 'Query' }, 'ho-input'],
  ['Textarea', { name: 'body' }, '<textarea'],
  ['Dropdown', { options: [{ value: 'a', label: 'A' }] }, '<select'],
  ['TextOption', { value: 'a', label: 'A' }, '<option'],
  ['Checkbox', { name: 'ok', text: 'OK' }, 'type="checkbox"'],
  ['Link', { text: 'Link', target_url: '/x' }, 'href="/x"'],
  ['IconText', { icon: '★', text: 'Star' }, 'ho-icon-text'],
  ['BulletedList', { texts: ['a'] }, '<ul'],
  ['Image', { image_url: '/a.png' }, '<img'],
  ['Avatar', { text: 'Ada' }, 'ho-avatar'],
  ['DataTable', {}, 'ho-table'],
  ['TableColumn', {}, ''],
  ['TableView', { columns: [{ field: 'a' }], rows: [{ a: '1' }] }, '<table'],
  ['TabBar', { tabs: [{ text: 'One', checked: true }] }, 'ho-tabs'],
  ['Menu', { label: 'menu' }, 'ho-menu'],
  ['MenuItem', { text: 'Open' }, 'Open'],
  ['Chart', { series: [{ points: [1, 2] }] }, '<polyline'],
  ['Header', {}, 'ho-header'],
  ['Footer', {}, 'ho-footer'],
  ['Navbar', { title: 'Nav' }, 'ho-navbar'],
  ['SideBar', {}, 'ho-sidebar'],
  ['Toolbar', {}, 'role="toolbar"'],
  ['ActionBar', {}, 'ho-actionbar'],
  ['CardSwiper', {}, 'ho-swiper'],
  ['NavMenu', {}, 'ho-navmenu'],
  ['PopupMenu', { label: 'More' }, '<details'],
  ['AnnotationText', { text: 'Note', annotation: 'why' }, 'ho-annotation'],
  ['Icon', { icon: '★' }, 'ho-icon'],
  ['IconNumber', { icon: '★', number: 3 }, 'ho-icon-number'],
  ['IconTitle', { icon: '★', title: 'Title' }, 'ho-icon-title'],
  ['IconNumberText', { icon: '★', number: 3, text: 'th' }, 'ho-icon-number-text'],
  ['IconNumberButton', { icon: '★', number: 3 }, 'ho-icon-number-button'],
  ['IconButton', { icon: '★', text: 'Go' }, 'ho-btn'],
  ['Video', { video_url: '/v.mp4' }, '<video'],
  ['StarRating', { rating: 3 }, 'ho-stars'],
  ['InputSwitch', { name: 'on', text: 'On' }, 'role="switch"'],
  ['MultiSelect', { name: 'tags', options: ['a', 'b'] }, 'ho-multi'],
  ['Calendar', { name: 'day' }, 'type="date"'],
  ['Qrcode', { code: 'abc' }, 'ho-qrcode'],
  ['Hero', { title: 'Hero', text: 'body' }, 'ho-hero'],
  ['Logo', { text: 'Logo' }, 'ho-logo'],
  ['Clock', { time: '12:00' }, 'ho-clock'],
  ['Decoration', {}, 'ho-decoration'],
  ['ElementOption', { text: 'custom' }, 'ho-option'],
]

const html = (type, props) => renderToStaticMarkup(<RenderTree node={el(type, props)} />)

describe.each(cases)('%s', (type, props, expected) => {
  it('maps to markup, not the Unknown fallback', () => {
    const markup = html(type, props)

    expect(markup).not.toContain('data-ho-unknown')
    if (expected) expect(markup).toContain(expected)
  })
})

describe('fallback contract', () => {
  it('draws the children of an object this client does not know', () => {
    const markup = renderToStaticMarkup(
      <RenderTree node={el('MapCanvas', {}, [el('PlainText', { text: 'still here' })])} />,
    )

    expect(markup).toContain('data-ho-unknown="MapCanvas"')
    expect(markup).toContain('still here')
  })
})
