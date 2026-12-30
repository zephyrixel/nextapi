// These assertions run in tsc against the regenerated API.
import type { Output, Params, ReadOperation, Schema } from '../src/api/http'
import type { QueryKey, Scope } from '../src/api/query-client'
import type { RouteSpec } from '../src/app/navigation'
import type { AccountScope } from '../src/features/accounts/types'
import type { PaymentMethod } from '../src/features/checkout/types'
import type { Page } from '../src/shared/tables'

type Expect<T extends true> = T
type Accepts<T, Input> = Input extends T ? true : false
type Rejects<T, Input> = Input extends T ? false : true

export type ContractChecks = [
  Expect<Accepts<AccountScope['actions'], readonly ['list', 'create', 'update']>>,
  Expect<Rejects<AccountScope['actions'], ['udpate']>>,
  Expect<Rejects<RouteSpec['handle']['actions'], ['approveRefund']>>,
  Expect<Rejects<Schema['Me']['actions'], string[]>>,
  Expect<Rejects<PaymentMethod, 'simulated'>>,
  Expect<Accepts<Page<Schema['CallView']>, Output<'listUsage'>>>,
  Expect<Accepts<QueryKey<'publicSite'>, readonly ['public', 'publicSite']>>,
  Expect<Accepts<QueryKey<'getOrder'>, readonly ['private', Scope, 'getOrder', { path: { id: string } }]>>,
  Expect<Rejects<ReadOperation, 'createOrder' | 'refreshSession' | 'endSession'>>,
  Expect<Accepts<{ header: { 'Idempotency-Key': string } }, Params<
    'transferRebate' | 'setAffiliates' | 'recordPayout' | 'saveProfiles' | 'saveTariff' |
    'publishModeration' | 'reviewModeration' | 'rebuildMinutes' | 'saveOpsPolicy' | 'setLogLevel' |
    'subscribeReports' | 'testReport' | 'cleanupUsage' | 'cancelCleanup' | 'saveProbeTemplate' | 'applyProbeTemplate'
  >>>,
  Expect<Rejects<Params<'getOperation'>, { path: { id: string } }>>,
  Expect<Rejects<Params<'createOrder'>, { body: Schema['OrderCreate'] }>>,
  Expect<Rejects<Schema['AccountPatch'], { enabled: null }>>,
  Expect<Accepts<Schema['AccountPatch'], { enabled: false; proxy_id: { mode: 'clear' } }>>,
  Expect<Rejects<Schema['AccountPatch'], { proxy_id: { mode: 'set' } }>>,
  Expect<Rejects<keyof Schema['CallView'], 'attempts' | 'cost' | 'exclusions'>>,
  Expect<Rejects<keyof Schema['KeyView'], 'delivery'>>,
]
