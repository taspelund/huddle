architecture a of e is
begin
  process (s)
  begin
    case s is
      when ALPHA | BETA | GAMMA | DELTA
          | EPSILON => x <= 1;
      when others => x <= 0;
    end case;
  end process;
end;
