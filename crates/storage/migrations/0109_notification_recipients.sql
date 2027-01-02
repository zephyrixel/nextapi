-- Application notifications choose the scope. NULL is administrators only.
CREATE FUNCTION notification_operators(required_scope text)
RETURNS TABLE(owner_id bigint, recipient text) LANGUAGE sql STABLE AS $$
    SELECT u.id, u.verified_email FROM users u
    WHERE u.enabled AND (u.admin OR required_scope=ANY(u.scopes))
$$;

-- Reuse the subscription and current authority check at enqueue and claim.
-- Daily scheduling may reserve a slot before an address is available.
CREATE FUNCTION report_recipients(required_scope text)
RETURNS TABLE(owner_id bigint, recipient text, hour_utc integer) LANGUAGE sql STABLE AS $$
    SELECT r.owner_id,u.recipient,r.hour_utc
    FROM report_preferences r JOIN notification_operators(required_scope) u USING(owner_id)
    WHERE r.enabled
$$;

CREATE FUNCTION notify_operators(category text, event_id bigint, summary text, required_scope text)
RETURNS void LANGUAGE sql AS $$
    INSERT INTO ops_mail(owner_id,kind,source,detail)
    SELECT owner_id,category,event_id,summary FROM report_recipients(required_scope)
    WHERE recipient IS NOT NULL ON CONFLICT DO NOTHING
$$;

-- First insertion of an alert, never a later count update, queues the failure report.
CREATE OR REPLACE FUNCTION notify_failure() RETURNS trigger LANGUAGE plpgsql AS $$
BEGIN
    PERFORM notify_operators('failure',NEW.id,
        format('Rule %s reached %s failures',NEW.rule_id,NEW.failures),'operations');
    RETURN NULL;
END $$;
DROP FUNCTION notify_operators(text,bigint,text);
