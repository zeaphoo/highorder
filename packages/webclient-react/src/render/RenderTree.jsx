/**
 * Walks a render-protocol tree and draws it with a component set.
 *
 *   <RenderTree node={tree} />
 *   <RenderTree node={tree} components={createComponentSet({ Card: MyCard })} />
 *   <RenderTree node={tree} onAction={(type, props) => …} />
 *
 * The tree is the one `@highorder/webclient-core` defines (`el` / `tx`), so it
 * is JSON, and this component is the only place that assumes React.
 */

import { defaultComponents, Unknown } from './components.jsx'

export function RenderTree({ node, components = defaultComponents, onAction }) {
  if (!node) {
    return null
  }

  if (node.kind === 'text') {
    return node.text
  }

  const Component = components[node.type] ?? Unknown
  const children = (node.children ?? []).map((child, index) => (
    <RenderTree key={child.key ?? index} node={child} components={components} onAction={onAction} />
  ))

  return (
    <Component node={node} props={node.props ?? {}} nodes={node.children ?? []} onAction={onAction}>
      {children}
    </Component>
  )
}
