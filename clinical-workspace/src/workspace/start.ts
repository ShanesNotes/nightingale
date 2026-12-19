import { Effect, Schema, Stream } from 'effect'
import { Runtime, Subscription } from 'foldkit'
import { AS_OF_BROADCAST_CHANNEL, type AsOfBroadcastMessage, type Feed } from '../monitor/snapshot.ts'
import { isPatientTime } from '../time.ts'
import { VITALS } from '../vitals.ts'
import {
  init,
  Message,
  Model,
  subscriptions as baseSubscriptions,
  update,
  type WorkspaceInitOptions,
} from './program.ts'
import { makeView } from './view.ts'

export type WorkspaceStartOptions = WorkspaceInitOptions & {
  readonly feed?: Feed
  readonly getFeed?: () => Feed | undefined
}

const broadcastSubscriptions = Subscription.make<Model, Message>()((entry) => ({
  broadcast: entry(
    {
      asOf: Schema.NullOr(Schema.Number),
      debrief: Schema.Boolean,
    },
    {
      modelToDependencies: (model) => ({
        asOf: model.screen === 'open' && model.mode === 'debrief' ? model.asOf : null,
        debrief: model.screen === 'open' && model.mode === 'debrief',
      }),
      dependenciesToStream: ({ asOf, debrief }) =>
        Stream.unwrap(
          Effect.sync(() => {
            if (typeof BroadcastChannel !== 'undefined') {
              const channel = new BroadcastChannel(AS_OF_BROADCAST_CHANNEL)
              const payload: AsOfBroadcastMessage =
                debrief && asOf !== null && isPatientTime(asOf) ? { kind: 'scrub', asOf } : { kind: 'live' }
              channel.postMessage(payload)
              channel.close()
            }
            return Stream.empty
          }),
        ),
    },
  ),
}))

export function start(container: HTMLElement, options: WorkspaceStartOptions = {}): void {
  const view = makeView(VITALS, {
    ...(options.feed !== undefined ? { feed: options.feed } : {}),
    ...(options.getFeed !== undefined ? { getFeed: options.getFeed } : {}),
  })
  const subscriptions = Subscription.aggregate(baseSubscriptions, broadcastSubscriptions)
  Runtime.run(Runtime.makeElement({ Model, init: () => init(options), update, view, subscriptions, container }))
}
