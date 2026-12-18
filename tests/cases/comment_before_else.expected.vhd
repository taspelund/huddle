architecture a of e is
begin
  process
  begin
    if c then
      x <= 1;
    -- before else
    else
      null;
    end if;
    if c then
      x <= 1;
    -- before elsif
    elsif d then
      x <= 2;
    end if;
  end process;
end;
