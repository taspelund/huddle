module m;
    always_comb
        case (x)
            a: y_d = valid != state ^ $clog2(
                {addr[addr], sel && data, (cnt), $clog2()},
                ready ? b : 8'hff * {/* b */ mask, addr}
            );
        endcase
endmodule
