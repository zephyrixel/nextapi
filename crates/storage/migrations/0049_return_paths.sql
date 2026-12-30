ALTER TABLE authorization_flows ADD COLUMN return_path text
    CHECK (return_path IN ('/auth/callback','/profile','/dashboard','/purchase'));
