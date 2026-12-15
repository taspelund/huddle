library ieee;
entity e is port (a : in bit; b : out bit); end;
architecture rtl of e is begin b <= not a; end architecture;
