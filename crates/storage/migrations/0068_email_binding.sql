ALTER TABLE email_challenges DROP CONSTRAINT email_challenges_purpose_check,
 ADD CHECK (purpose IN ('register','reset','login','bind'));
CREATE INDEX verified_domains ON users((split_part(verified_email,'@',2))) WHERE verified_email IS NOT NULL;
