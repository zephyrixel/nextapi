import { Menu } from 'lucide-react'
import { lazy, Suspense, useEffect, useRef, useState, type ReactNode } from 'react'
import { useTranslation } from 'react-i18next'
import { useLocation, useNavigation } from 'react-router'

const NavigationSheet = lazy(() => import('./NavigationSheet'))

export function MobileNavigation({ children, className }: { children: ReactNode; className: string }) {
  const { t } = useTranslation()
  const { key } = useLocation()
  const navigation = useNavigation()
  const [openKey, setOpenKey] = useState<string>()
  const open = openKey === key && navigation.state === 'idle'
  const trigger = useRef<HTMLButtonElement>(null)
  useEffect(() => setOpenKey(undefined), [key])

  return (
    <div className={className}>
      <button
        ref={trigger}
        className="tool-button"
        aria-label={t('openNav')}
        aria-haspopup="dialog"
        aria-expanded={open}
        onClick={() => setOpenKey(key)}
      >
        <Menu aria-hidden="true" />
      </button>
      {open && (
        <Suspense fallback={<span className="sr-only" role="status">{t('loading')}</span>}>
          <NavigationSheet onClose={() => setOpenKey(undefined)} trigger={trigger}>
            {children}
          </NavigationSheet>
        </Suspense>
      )}
    </div>
  )
}
