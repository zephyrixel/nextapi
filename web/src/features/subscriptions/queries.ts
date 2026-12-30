import { useQuery } from '@tanstack/react-query'
import { useRef, useState } from 'react'
import type { Params } from '@/api/http'
import { BillingError, readBilling } from '../orders/public'

type Read = 'getWallet' | 'listNotices' | 'listSubscriptions' | 'myRedemptions' | 'myReferrals'

export function useBenefits<Op extends Read>(op: Op, params: Params<NoInfer<Op>>) {
  const { data, isPending, error, refetch, dataUpdatedAt, isFetching } = useQuery({
    queryKey: op === 'getWallet' ? [op] : [op, params],
    queryFn: context => readBilling(op, params, context),
    gcTime: 0,
  })
  const inaccessible = error instanceof BillingError && error.inaccessible
  return {
    data: inaccessible ? undefined : data,
    status: {
      pending: isPending, refreshing: isFetching, error,
      updated: inaccessible ? 0 : dataUpdatedAt,
      retry: () => void refetch(),
    },
  }
}

export function useCursor() {
  const [history, setHistory] = useState<string[]>([])
  const heading = useRef<HTMLHeadingElement>(null)
  const cursor = history.at(-1)
  function goTo(page: string[]) {
    heading.current?.focus()
    setHistory(page)
  }
  return {
    heading,
    query: cursor ? { cursor } : {},
    first: () => goTo([]),
    previous: () => goTo(history.slice(0, -1)),
    next: (value: string) => goTo([...history, value]),
    page: history.length + 1,
  }
}
